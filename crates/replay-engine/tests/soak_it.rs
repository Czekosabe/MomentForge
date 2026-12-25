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
fn check_limits(
    total_s: u64,
    authorisation: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if total_s > FULL_LIMIT_S {
        return Err(format!(
            "a run of {total_s} s is longer than the hard limit of {FULL_LIMIT_S} s"
        ));
    }
    if total_s > SMOKE_LIMIT_S {
        authorisation().map_err(|why| {
            format!(
                "a run of {total_s} s is longer than the {SMOKE_LIMIT_S} s smoke limit and the full trial is not authorised: {why}"
            )
        })?;
    }
    Ok(())
}

/// The authorisation of the REAL repository: the decision named by `MF_SOAK_FULL` must exist in the committed `docs/DECISIONS.md`, name this very plan and
/// scope, and be valid today. A non-empty string is worth nothing.
fn real_authorisation() -> Result<(), String> {
    let id = std::env::var("MF_SOAK_FULL").unwrap_or_default();
    let root = common::repo_root();
    let decisions = std::fs::read_to_string(root.join("docs").join("DECISIONS.md"))
        .map_err(|e| format!("docs/DECISIONS.md unreadable: {e}"))?;
    let plan = std::fs::read_to_string(
        root.join("docs")
            .join("procedures")
            .join("INSTANT_REPLAY_STABILITY_8H.md"),
    )
    .map_err(|e| format!("the plan is unreadable: {e}"))?;
    let clean = std::process::Command::new("git")
        .args(["status", "--porcelain", "--", "docs/DECISIONS.md"])
        .current_dir(&root)
        .output()
        .is_ok_and(|o| o.status.success() && o.stdout.is_empty());
    common::judge::authorise_full(&common::judge::Authorisation {
        decision_id: &id,
        decisions_text: &decisions,
        decisions_committed: clean,
        plan_text: &plan,
        today_days: common::judge::today_days(),
    })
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
    assert!(check_limits(SMOKE_LIMIT_S, || Err("none".into())).is_ok());
    assert!(check_limits(SMOKE_LIMIT_S + 1, || Err("none".into())).is_err());
    assert!(check_limits(SMOKE_LIMIT_S + 1, || Err("no decision".into())).is_err());
    assert!(check_limits(8 * 3600, || Ok(())).is_ok());
    assert!(check_limits(FULL_LIMIT_S, || Ok(())).is_ok());
    assert!(check_limits(FULL_LIMIT_S + 1, || Ok(())).is_err());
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

fn dir_bytes(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_bytes(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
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
    check_limits(total_s, real_authorisation).expect("limits");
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
    let ffmpeg = cfg.ffmpeg.clone();
    let session = 21u8;
    let (prov, _c) = SynthProvider::new(
        1920,
        1080,
        60,
        3,
        Some((total_s + 15) * 60),
        Duration::from_millis(1500),
        21,
    );
    let engine = Engine::start(
        cfg.clone(),
        Box::new(prov.with_noise_rows(270).with_session(session)),
    )
    .expect("start");
    let origin = engine.origin();
    let mut peak_model_bytes = 0u64;
    let mut peak_buffer_dir = 0u64;
    let mut peak_library_dir = 0u64;
    let mut csv = std::fs::File::create(work.join("soak.csv")).expect("csv");
    writeln!(csv, "t_s,free_bytes,buffer_bytes,segments,pinned,active_saves,frames_written,fragments_rejected,encoder_starts,buffer_dir_bytes,library_dir_bytes").expect("csv");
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
            let (bdir, ldir) = (dir_bytes(&work.join("buffer")), dir_bytes(&library));
            peak_model_bytes = peak_model_bytes.max(st.bytes);
            peak_buffer_dir = peak_buffer_dir.max(bdir);
            peak_library_dir = peak_library_dir.max(ldir);
            writeln!(
                csv,
                "{el},{free},{},{},{},{},{},{},{},{bdir},{ldir}",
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
                // everything the judge will expect is written down NOW, from this test's own clock, before any file exists
                let accepted = Instant::now();
                let claim = common::judge::Claim {
                    id: idx as u64 + 1,
                    session,
                    t_us: accepted.duration_since(origin).as_micros() as u64,
                    requested_us: p.length_s * 1_000_000,
                    history_start_us: 0,
                    fps: 60,
                    tracks: 3,
                };
                let h = engine
                    .request_save(accepted, Duration::from_secs(p.length_s), &clips)
                    .expect("accepted");
                assert_eq!(h.t_us, claim.t_us, "T is bound at the acceptance");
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
                handles.push((idx, p.length_s, h, claim));
                last_issue_s = el;
                idx += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let mut bad = Vec::new();
    let mut no_evidence = Vec::new();
    for (i, len, h, claim) in handles {
        let rep = h.wait(Duration::from_secs(180)).expect("report");
        if rep.failure.is_some() || !rep.complete {
            bad.push(format!("save {}: {rep:?}", i + 1));
            continue;
        }
        let path = rep.path.clone().expect("clip");
        let frames = replay_engine::verify::read_frames(&ffmpeg, &path, Some(&call_log))
            .expect("decode pictures");
        let pcm = replay_engine::verify::decode_audio(
            &ffmpeg,
            &path,
            3,
            path.parent().expect("dir"),
            false,
            Some(&call_log),
        )
        .expect("decode audio");
        let verdict = common::judge::judge(
            &claim,
            &common::judge::Observation {
                frames: &frames,
                pcm: &pcm,
                delay: 0,
                report_t_us: rep.t_us,
                report_x_us: rep.x_us,
            },
        );
        println!(
            "SOAK save {} ({len} s): ready {} ms, T={} us X={} us, {} pictures, {} audio tracks: {verdict:?}",
            i + 1,
            rep.ready_ms,
            claim.t_us,
            claim.expectation().x_us,
            frames.len(),
            pcm.len()
        );
        match verdict {
            common::judge::Evidence::Pass => {}
            common::judge::Evidence::Fail(why) => bad.push(format!("save {}: {why:?}", i + 1)),
            common::judge::Evidence::Unproven(why) => {
                no_evidence.push(format!("save {}: {why}", i + 1))
            }
        }
    }
    println!(
        "SOAK peaks: model {peak_model_bytes} B, directory sizes: buffer {peak_buffer_dir} B, library {peak_library_dir} B (model limit {limit} B; emergency stop at 1.25 x, PASS needs the normal limit)"
    );
    let st = engine.stats();
    println!("SOAK final stats: {st:?}");
    let stop = engine.stop(Duration::from_secs(20));
    println!(
        "SOAK stop: exit {:?}, leftover {}",
        stop.encoder_exit_code, stop.leftover_files
    );
    assert!(
        no_evidence.is_empty(),
        "NO EVIDENCE (a detector failed; the run proves nothing): {no_evidence:#?}"
    );
    assert!(bad.is_empty(), "{bad:#?}");
    assert!(
        peak_model_bytes <= limit,
        "PASS needs the buffer at the normal limit, not only under the emergency one: peak {peak_model_bytes} > {limit}"
    );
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

// ---------------------------------------------------------------------------------------------------------------------------------------------------------
// Task 054: the events of the full plan (source rotation every 2 h, encoder failure at 3 h, application crash and restart at 5 h, controlled no-space at 6 h),
// their order when they coincide, and what every session must show afterwards. Pure logic: it runs in the ordinary test run, on a virtual clock.
// ---------------------------------------------------------------------------------------------------------------------------------------------------------

/// Order of simultaneous steps = the order of the variants: a source change first (it defines the session the rest happens in), then a failure of the
/// encoder, then a crash of the whole application, then the explicit restart, then the start and the end of the no-space window, and a save LAST (it sees the
/// state the events left). Two events with the same second never run in parallel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum EventKind {
    SourceRotation,
    EncoderFailure,
    AppCrash,
    /// The explicit test command that enables Instant Replay again and selects the source again: nothing starts by itself after a crash or a failure.
    Restart,
    NoSpaceStart,
    NoSpaceEnd,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    Event(EventKind),
    Save { index: usize, length_s: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    at_s: u64,
    what: What,
    /// A save that falls into a downtime or into the no-space window: the expected outcome is a refusal or a failure, never a clip.
    expects_clip: bool,
}

/// The default events of the 8 h plan (seconds from the start of the trial), relative to a total of `total_s`; `downtime_s` is the time between a failure or a
/// crash and the explicit restart, and the length of the no-space window.
fn plan_events(total_s: u64, downtime_s: u64) -> Vec<(u64, EventKind)> {
    let h = total_s / 8; // one eighth: 1 h of the 8 h plan
    let mut e = vec![
        (2 * h, EventKind::SourceRotation),
        (3 * h, EventKind::EncoderFailure),
        (3 * h + downtime_s, EventKind::Restart),
        (4 * h, EventKind::SourceRotation),
        (5 * h, EventKind::AppCrash),
        (5 * h + downtime_s, EventKind::Restart),
        (6 * h, EventKind::SourceRotation),
        (6 * h, EventKind::NoSpaceStart),
        (6 * h + downtime_s, EventKind::NoSpaceEnd),
    ];
    e.sort_by_key(|(t, k)| (*t, *k));
    e
}

fn timeline(saves: &[Planned], events: &[(u64, EventKind)], downtime_s: u64) -> Vec<Step> {
    let down: Vec<(u64, u64)> = events
        .iter()
        .filter(|(_, k)| {
            matches!(
                k,
                EventKind::EncoderFailure | EventKind::AppCrash | EventKind::NoSpaceStart
            )
        })
        .map(|(t, _)| (*t, *t + downtime_s))
        .collect();
    let mut steps: Vec<Step> = events
        .iter()
        .map(|(t, k)| Step {
            at_s: *t,
            what: What::Event(*k),
            expects_clip: false,
        })
        .collect();
    for (i, p) in saves.iter().enumerate() {
        let in_down = down.iter().any(|(a, b)| p.at_s >= *a && p.at_s < *b);
        steps.push(Step {
            at_s: p.at_s,
            what: What::Save {
                index: i,
                length_s: p.length_s,
            },
            expects_clip: !in_down,
        });
    }
    // stable by (second, rank): events by their kind, a save after every event of the same second
    steps.sort_by_key(|s| {
        (
            s.at_s,
            match s.what {
                What::Event(k) => k as u8,
                What::Save { .. } => 100,
            },
        )
    });
    steps
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SessionExpectation {
    start_s: u64,
    end_s: u64,
    /// The history encoder starts once per session: a failure ends the session, a new one begins only with the explicit restart.
    encoder_starts: u32,
    ends_by: &'static str,
}

fn expected_sessions(steps: &[Step], total_s: u64) -> Vec<SessionExpectation> {
    let mut out = Vec::new();
    let mut start = Some(0u64);
    for s in steps {
        let What::Event(k) = s.what else { continue };
        match k {
            EventKind::SourceRotation => {
                if let Some(st) = start.take() {
                    out.push(SessionExpectation {
                        start_s: st,
                        end_s: s.at_s,
                        encoder_starts: 1,
                        ends_by: "source rotation",
                    });
                }
                start = Some(s.at_s);
            }
            EventKind::EncoderFailure | EventKind::AppCrash => {
                if let Some(st) = start.take() {
                    let by = if k == EventKind::AppCrash {
                        "application crash"
                    } else {
                        "encoder failure"
                    };
                    out.push(SessionExpectation {
                        start_s: st,
                        end_s: s.at_s,
                        encoder_starts: 1,
                        ends_by: by,
                    });
                }
            }
            EventKind::Restart => start = Some(s.at_s),
            EventKind::NoSpaceStart | EventKind::NoSpaceEnd => {}
        }
    }
    if let Some(st) = start {
        out.push(SessionExpectation {
            start_s: st,
            end_s: total_s,
            encoder_starts: 1,
            ends_by: "end of the trial",
        });
    }
    out
}

#[test]
fn simultaneous_events_have_one_fixed_order_and_a_save_always_comes_last() {
    let saves = plan(
        8 * 3600,
        300,
        Schedule::Every { period_s: 420 },
        &[15, 30, 60, 120, 300],
        300,
        10,
    );
    let ev = plan_events(8 * 3600, 120);
    let steps = timeline(&saves, &ev, 120);
    // at 6 h: the rotation, then the start of the no-space window (the window therefore applies to the NEW session)
    let at6: Vec<&What> = steps
        .iter()
        .filter(|s| s.at_s == 6 * 3600)
        .map(|s| &s.what)
        .collect();
    assert_eq!(at6[0], &What::Event(EventKind::SourceRotation));
    assert_eq!(at6[1], &What::Event(EventKind::NoSpaceStart));
    // a save in the same second as an event follows it
    let a_save_second = EventKind::SourceRotation;
    let forced = timeline(
        &[Planned {
            at_s: 2 * 3600,
            length_s: 30,
            overlaps_previous: false,
        }],
        &plan_events(8 * 3600, 120),
        120,
    );
    let at2: Vec<&What> = forced
        .iter()
        .filter(|s| s.at_s == 2 * 3600)
        .map(|s| &s.what)
        .collect();
    assert_eq!(at2[0], &What::Event(a_save_second));
    assert!(matches!(at2[1], What::Save { .. }));
    // the whole timeline is sorted by time and deterministic
    assert!(steps.windows(2).all(|w| w[0].at_s <= w[1].at_s));
    assert_eq!(steps, timeline(&saves, &ev, 120));
    // after a crash or a failure nothing starts by itself: a Restart event follows each, exactly once
    let kinds: Vec<EventKind> = steps
        .iter()
        .filter_map(|s| {
            if let What::Event(k) = s.what {
                Some(k)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        kinds.iter().filter(|k| **k == EventKind::Restart).count(),
        2
    );
    for (i, k) in kinds.iter().enumerate() {
        if matches!(k, EventKind::EncoderFailure | EventKind::AppCrash) {
            assert!(
                kinds[i + 1..].contains(&EventKind::Restart),
                "no restart after {k:?}"
            );
        }
    }
}

#[test]
fn the_full_schedule_on_a_virtual_clock_keeps_its_counts_sessions_and_downtimes() {
    // 8 h in microseconds of wall time: the schedule is walked, nothing sleeps and nothing is started
    let total = 8 * 3600;
    let saves = plan(
        total,
        300,
        Schedule::Every { period_s: 420 },
        &[15, 30, 60, 120, 300],
        300,
        10,
    );
    assert_eq!(saves.len(), 68);
    let ev = plan_events(total, 120);
    let steps = timeline(&saves, &ev, 120);
    let (mut issued, mut refused, mut sessions_open) = (0usize, 0usize, 1usize);
    let mut clock = 0u64;
    for s in &steps {
        assert!(s.at_s >= clock, "time never runs backwards");
        clock = s.at_s;
        match &s.what {
            What::Save { .. } if s.expects_clip => issued += 1,
            What::Save { .. } => refused += 1,
            What::Event(EventKind::Restart) => sessions_open += 1,
            What::Event(EventKind::SourceRotation) => sessions_open += 1,
            _ => {}
        }
    }
    assert_eq!(issued + refused, 68, "every planned save is accounted for");
    assert!(
        refused <= 3,
        "only the saves inside a downtime are refused: {refused}"
    );
    assert!(issued >= 65);
    // sessions: 0-2h, 2h-3h(failure), restart 3h..4h, 4h-5h(crash), restart 5h..6h, 6h-8h  => the rotation at 6 h opens the last one
    let ses = expected_sessions(&steps, total);
    assert_eq!(sessions_open, 1 + 3 + 2);
    assert_eq!(
        ses.iter()
            .map(|s| (s.start_s / 3600, s.ends_by))
            .collect::<Vec<_>>(),
        vec![
            (0, "source rotation"),
            (2, "encoder failure"),
            (3, "source rotation"), // the restart after the failure at 3 h opens a session that the 4 h rotation ends
            (4, "application crash"),
            (5, "source rotation"),
            (6, "end of the trial"),
        ]
    );
    assert!(
        ses.iter().all(|s| s.encoder_starts == 1),
        "one history encoder start per session, never a restart inside one"
    );
    assert!(ses.windows(2).all(|w| w[0].end_s <= w[1].start_s + 3600));
}

#[test]
fn the_shortened_real_trial_keeps_the_same_order_in_at_most_600_s() {
    let total = 540;
    let ev = plan_events(total, 20);
    assert!(ev.iter().all(|(t, _)| *t <= total));
    assert_eq!(
        ev.iter().map(|(_, k)| *k).collect::<Vec<_>>(),
        plan_events(8 * 3600, 20)
            .iter()
            .map(|(_, k)| *k)
            .collect::<Vec<_>>(),
        "the same events in the same order as the 8 h plan"
    );
    let saves = plan(
        total,
        45,
        Schedule::Every { period_s: 40 },
        &[10, 20, 40],
        40,
        4,
    );
    let steps = timeline(&saves, &ev, 20);
    assert!(steps.iter().all(|s| s.at_s <= total));
    assert!(
        total <= SMOKE_LIMIT_S,
        "a synthetic trial of this session stays within the smoke limit"
    );
}
