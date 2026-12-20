//! Task 050: the exact Save Clip on the real engine (real FFmpeg/NVENC, synthetic generator, nothing captured).
mod common;

use replay_engine::synth::{SynthControl, SynthProvider};
use replay_engine::verify::{
    TrackAudio, analyse_track, check_sequence, container_times, decode_audio, read_frames,
};
use replay_engine::{Cause, Engine, EngineConfig, ExportStrategy, SaveReport};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Rig {
    clips: PathBuf,
    call_log: PathBuf,
    cfg: EngineConfig,
}

fn rig(tag: &str, history_s: u64, strategy: ExportStrategy) -> Rig {
    let work = common::work_dir(tag);
    let library = work.join("Library");
    let clips = library.join("Clips");
    std::fs::create_dir_all(&clips).expect("clips");
    let call_log = work.join("calls.log");
    let mut cfg = common::config(&work.join("buffer"), &library, &call_log);
    cfg.history = Duration::from_secs(history_s);
    cfg.strategy = strategy;
    Rig {
        clips,
        call_log,
        cfg,
    }
}

fn start(r: &Rig, slots: u64) -> (Engine, Arc<SynthControl>) {
    let (prov, ctl) = SynthProvider::new(
        1920,
        1080,
        60,
        3,
        Some(slots),
        Duration::from_millis(1500),
        11,
    );
    let e = Engine::start(r.cfg.clone(), Box::new(prov.with_noise_rows(270))).expect("start");
    (e, ctl)
}

fn wait_until(engine: &Engine, secs: f64) {
    let at = engine.origin() + Duration::from_secs_f64(secs);
    while Instant::now() < at {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The frozen frame rule, written independently of the planner: a picture n is in the clip iff T - X <= n/60 < T.
fn expected(t_us: u64, x_us: u64) -> (u64, u64) {
    let lo = t_us - x_us;
    let first = (lo * 60).div_ceil(1_000_000);
    let end = (t_us * 60).div_ceil(1_000_000);
    (first, end - 1)
}

/// No technical file is left in the library folder: only finished clips.
fn assert_library_clean(r: &Rig, label: &str) {
    for e in std::fs::read_dir(&r.clips).expect("clips").flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        assert!(
            !n.starts_with('.') && n.ends_with(".mp4"),
            "{label}: a technical file in the library folder: {n}"
        );
    }
}

fn check_clip(r: &Rig, rep: &SaveReport, label: &str) {
    assert_library_clean(r, label);
    let (a, b) = expected(rep.t_us, rep.x_us.min(rep.t_us));
    println!(
        "{label}: T={} X={} expect {a}..={b} report {:?}..={:?}",
        rep.t_us, rep.x_us, rep.first_slot, rep.last_slot
    );
    let path = rep.path.clone().expect("clip");
    let frames = read_frames(&r.cfg.ffmpeg, &path, Some(&r.call_log)).expect("decode");
    let seq = check_sequence(&frames);
    println!("{label}: decoded {seq:?}");
    assert_eq!(seq.first.map(u64::from), Some(a), "{label}: first picture");
    assert_eq!(seq.last.map(u64::from), Some(b), "{label}: last picture");
    assert_eq!(seq.frames as u64, b - a + 1, "{label}: picture count");
    assert!(
        seq.gaps == 0 && seq.repeats == 0 && seq.unreadable == 0 && seq.out_of_order == 0,
        "{label}: {seq:?}"
    );
}

/// Audio: every track decoded and read against the clip's OWN picture numbers (the first picture read back from the clip says where the audio must start).
fn check_audio(
    r: &Rig,
    path: &std::path::Path,
    first_pic: u64,
    t_us: u64,
    ignore_editlist: bool,
    label: &str,
) -> Vec<TrackAudio> {
    let dir = path.parent().expect("dir");
    let pcm = decode_audio(
        &r.cfg.ffmpeg,
        path,
        3,
        dir,
        ignore_editlist,
        Some(&r.call_log),
    )
    .expect("audio");
    let delay = if ignore_editlist { 1024 } else { 0 };
    let out: Vec<TrackAudio> = pcm
        .iter()
        .enumerate()
        .map(|(i, p)| analyse_track(p, i, first_pic * 800, delay))
        .collect();
    // nothing of the source after T: what follows the last true sample (the codec's padding) stays below the detection threshold
    let end_idx = ((t_us * 48).div_ceil(1000) - first_pic * 800) as usize + delay;
    for (i, p) in pcm.iter().enumerate() {
        let tail = p.get(end_idx..).map_or(0, |t| {
            t.iter().map(|v| v.saturating_abs()).max().unwrap_or(0)
        });
        println!(
            "{label}: track {i}: decoded {} samples, true end at {end_idx} ({} padding samples), peak after the end {tail}",
            p.len(),
            p.len().saturating_sub(end_idx)
        );
        assert!(p.len() >= end_idx, "{label}: track {i} ends before T");
        assert!(
            tail < 4_800,
            "{label}: track {i}: source audio after T (peak {tail})"
        );
        assert!(
            out[i]
                .partials
                .last()
                .is_none_or(
                    |(s, l)| (s + *l as i64 - (first_pic * 800) as i64) as usize <= end_idx + 1
                ),
            "{label}: track {i}: a burst runs past T"
        );
    }
    for (i, t) in out.iter().enumerate() {
        println!(
            "{label}: audio track {i} (edit list {}): {t:?}",
            if ignore_editlist {
                "ignored"
            } else {
                "honoured"
            }
        );
    }
    out
}

fn check_times(r: &Rig, path: &std::path::Path, label: &str) {
    let t = container_times(&r.cfg.ffprobe, path, Some(&r.call_log)).expect("times");
    println!("{label}: container times (type, start, duration) {t:?}");
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn the_first_exact_clip_starts_and_ends_on_the_pictures_of_the_frozen_rule() {
    let r = rig("exact1", 40, ExportStrategy::Exact);
    let (engine, _ctl) = start(&r, 60 * 60);
    wait_until(&engine, 25.37);
    let h = engine
        .request_save(Instant::now(), Duration::from_secs(10), &r.clips)
        .expect("save");
    let rep = h.wait(Duration::from_secs(120)).expect("report");
    println!("EXACT1 {rep:?}");
    check_clip(&r, &rep, "exact1");
    let first = rep.first_slot.expect("first");
    let a = check_audio(
        &r,
        rep.path.as_ref().expect("clip"),
        first,
        rep.t_us,
        false,
        "exact1",
    );
    check_times(&r, rep.path.as_ref().expect("clip"), "exact1");
    for t in &a {
        assert_eq!((t.missing, t.unidentified), (0, 0), "{t:?}");
    }
    let stats = engine.stats();
    assert_eq!(stats.encoder_starts, 1);
    engine.stop(Duration::from_secs(10));
}

/// The decisive test of Task 050 (frozen plan: perf-results/task050/plan.md): >= 335 s of controlled CFR 60 FPS from picture 0, history 300 s, two Save Clip
/// commands 10 s apart, each inside a fragment that is still being written, 300 s each. The expectations are computed from the T that was recorded at the
/// acceptance and written down BEFORE any clip exists.
#[test]
#[ignore = "real FFmpeg, ~12 minutes; scripts/test-replay-engine.ps1 -Filter decisive"]
fn decisive_two_five_minute_clips_inside_open_fragments_ten_seconds_apart() {
    let mut r = rig("decisive", 300, ExportStrategy::Exact);
    r.cfg.max_bytes = 1536 * 1024 * 1024;
    r.cfg.max_segments = 500;
    r.cfg.export_budget_bytes = 6 * 1024 * 1024 * 1024;
    let (engine, ctl) = start(&r, 60 * 345);
    let frozen_path = r.clips.parent().expect("lib").join("frozen.txt");
    let mut frozen = String::new();
    let mut handles = Vec::new();
    for (k, target) in [310.5f64, 320.5].into_iter().enumerate() {
        let (before, after) = ((2 * k + 1) as u8, (2 * k + 2) as u8);
        wait_until(&engine, target - 0.25);
        let m1 = ctl.set_marker(before);
        wait_until(&engine, target - 0.06);
        ctl.set_marker(0);
        wait_until(&engine, target);
        let stats_before = engine.stats();
        let accepted = Instant::now();
        let h = engine
            .request_save(accepted, Duration::from_secs(300), &r.clips)
            .expect("save");
        let (a, b) = expected(h.t_us, h.x_us);
        let line = format!(
            "clip {k}: T={} us X={} us -> pictures {a}..={b} ({} pictures); marker {before} from slot {m1}; fragments accepted so far {}\n",
            h.t_us,
            h.x_us,
            b - a + 1,
            stats_before.fragments_accepted
        );
        print!("FROZEN {line}");
        frozen.push_str(&line);
        std::fs::write(&frozen_path, &frozen).expect("frozen");
        wait_until(&engine, target + 0.06);
        let m2 = ctl.set_marker(after);
        wait_until(&engine, target + 0.2);
        ctl.set_marker(0);
        println!("clip {k}: marker {after} from slot {m2}");
        handles.push((h, before, after));
    }
    let mut reports = Vec::new();
    for (h, _, _) in &handles {
        let rep = h.wait(Duration::from_secs(600)).expect("report");
        println!("DECISIVE {rep:?}");
        reports.push(rep);
    }
    wait_until(&engine, 335.0);
    let stats = engine.stats();
    println!("CONTINUITY {stats:?}");
    let markers = ctl.marker_log();
    println!("MARKERS {markers:?}");
    for (k, ((h, before, after), rep)) in handles.iter().zip(&reports).enumerate() {
        let label = format!("decisive{k}");
        assert!(rep.failure.is_none(), "{label}: {rep:?}");
        let (a, b) = expected(h.t_us, h.x_us);
        assert_eq!(
            (rep.first_slot, rep.last_slot),
            (Some(a), Some(b)),
            "{label}"
        );
        assert_eq!(b - a + 1, 18_000);
        let path = rep.path.clone().expect("clip");
        let frames = read_frames(&r.cfg.ffmpeg, &path, Some(&r.call_log)).expect("decode");
        let seq = check_sequence(&frames);
        println!("{label}: decoded {seq:?}");
        assert_eq!(seq.first.map(u64::from), Some(a), "{label}: first picture");
        assert_eq!(seq.last.map(u64::from), Some(b), "{label}: last picture");
        assert_eq!(seq.frames, 18_000);
        assert!(
            seq.gaps == 0 && seq.repeats == 0 && seq.unreadable == 0 && seq.out_of_order == 0,
            "{label}: {seq:?}"
        );
        // the action marker just before T is in the clip, the one just after T is not
        let n_before = frames
            .iter()
            .filter(|f| f.marker == Some(u32::from(*before)))
            .count();
        let n_after = frames
            .iter()
            .filter(|f| f.marker == Some(u32::from(*after)))
            .count();
        println!(
            "{label}: pictures with marker {before}: {n_before}, with marker {after}: {n_after}"
        );
        assert!(n_before > 0, "{label}: the marker before T is in the clip");
        assert_eq!(n_after, 0, "{label}: the marker after T is not in the clip");
        // audio: three tracks, nothing after T, honoured and ignored edit list
        for ignore in [false, true] {
            let aud = check_audio(&r, &path, a, h.t_us, ignore, &label);
            for (i, t) in aud.iter().enumerate() {
                assert_eq!(
                    (t.missing, t.unidentified),
                    (0, 0),
                    "{label} track {i}: {t:?}"
                );
                assert!(t.bursts > 2_900, "{label} track {i}: {t:?}");
                assert!(
                    t.offset_min.is_some_and(|o| o.abs() <= 2.0)
                        && t.offset_max.is_some_and(|o| o.abs() <= 2.0),
                    "{label} track {i}: {t:?}"
                );
                assert!(
                    t.drift_ms_per_min.is_some_and(|d| d.abs() < 0.1),
                    "{label} track {i}: {t:?}"
                );
            }
        }
        check_times(&r, &path, &label);
    }
    assert_eq!(stats.encoder_starts, 1, "one encoder for the whole session");
    let stop = engine.stop(Duration::from_secs(20));
    println!("STOP {stop:?}");
    assert_eq!(stop.leftover_files, 0);
}

/// Diagnostic (Task 050): re-reads a finished clip named by the environment (MF_DIAG_CLIP, MF_DIAG_FIRST) and lists every burst that is off by more than a sample.
#[test]
#[ignore = "diagnostic of an existing clip"]
fn diagnose_a_finished_clip_audio() {
    let (Ok(clip), Ok(first)) = (
        std::env::var("MF_DIAG_CLIP"),
        std::env::var("MF_DIAG_FIRST"),
    ) else {
        return;
    };
    let first: u64 = first.parse().expect("first");
    let work = common::work_dir("diag");
    let r = rig("diag2", 10, ExportStrategy::Exact);
    let pcm = decode_audio(
        &r.cfg.ffmpeg,
        std::path::Path::new(&clip),
        3,
        &work,
        false,
        Some(&r.call_log),
    )
    .expect("audio");
    for (i, p) in pcm.iter().enumerate() {
        let t = analyse_track(p, i, first * 800, 0);
        println!("DIAG track {i}: {t:?}");
        if let (Ok(per), 1) = (
            std::env::var("MF_DIAG_PERIOD").map(|v| v.parse::<i64>().unwrap_or(0)),
            i,
        ) {
            let exp = per * 4800 + 1584 - (first * 800) as i64;
            let freq = 500.0 + 100.0 * per.rem_euclid(40) as f64;
            let line: Vec<String> = (-30i64..=30)
                .map(|lag| {
                    let at = (exp + lag) as usize;
                    let sc: f64 = (0..960usize)
                        .map(|k| {
                            f64::from(p[at + k])
                                * (2.0
                                    * std::f64::consts::PI
                                    * freq
                                    * ((per * 4800 + 1584) as f64 + k as f64)
                                    / 48_000.0)
                                    .sin()
                        })
                        .sum();
                    format!("{lag}:{:.0}", sc / 1e6)
                })
                .collect();
            println!("DIAGSC {}", line.join(" "));
            let head: Vec<String> = (exp - 20..exp + 60)
                .map(|j| p[j as usize].to_string())
                .collect();
            println!("DIAGHEAD {}", head.join(" "));
            let tail: Vec<String> = (exp + 930..exp + 990)
                .map(|j| p[j as usize].to_string())
                .collect();
            println!("DIAGTAIL {}", tail.join(" "));
        }
        let bursts = replay_engine::verify::find_bursts(p);
        let win = [0i64, 1584, 3168][i];
        for (k, b) in bursts.iter().enumerate() {
            let per = b.period_mod;
            let abs = b.start as i64 + (first * 800) as i64 - win;
            let nominal = (abs as f64 / 4800.0).round() as i64 * 4800 + win - (first * 800) as i64;
            let d = b.start as i64 - nominal;
            if d.abs() > 4 && k > 0 && k + 1 < bursts.len() {
                println!(
                    "DIAG track {i} burst {k}: start {} nominal {nominal} d {d} len {} period_mod {per:?}",
                    b.start, b.len
                );
            }
        }
    }
}

fn assert_audio_clean(a: &[TrackAudio], label: &str) {
    assert_eq!(a.len(), 3, "{label}");
    for (i, t) in a.iter().enumerate() {
        assert_eq!(
            (t.missing, t.unidentified),
            (0, 0),
            "{label} track {i}: {t:?}"
        );
        assert!(
            t.offset_min.is_some_and(|o| o.abs() <= 2.0)
                && t.offset_max.is_some_and(|o| o.abs() <= 2.0),
            "{label} track {i}: {t:?}"
        );
    }
}

fn accept_at(engine: &Engine, t_us: u64) -> Instant {
    engine.origin() + Duration::from_micros(t_us)
}

/// K5: GOP boundary, one picture on each side of it, any instant between two pictures, a command handled long after it was accepted. T is chosen on the
/// session timeline (an accepted-at instant in the past), so every expectation is fixed before any clip exists.
#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn clips_cut_at_gop_boundaries_between_pictures_and_after_a_late_handling_are_exact() {
    let r = rig("short-cases", 40, ExportStrategy::Exact);
    let (engine, _ctl) = start(&r, 60 * 52);
    wait_until(&engine, 38.5);
    let cases: [(&str, u64, u64); 7] = [
        ("long-after-acceptance", 12_300_000, 2_000_000),
        ("on-the-fragment-boundary", 30_000_000, 10_000_000),
        ("one-microsecond-after-it", 30_000_001, 10_000_000),
        ("one-microsecond-before-it", 29_999_999, 10_000_000),
        ("half-a-picture-after-it", 30_008_333, 10_000_000),
        ("one-picture-after-it", 30_016_667, 10_000_000),
        ("inside-a-fragment-7.5s", 33_456_789, 7_500_000),
    ];
    let mut out = Vec::new();
    for (name, t, x) in cases {
        let h = engine
            .request_save(accept_at(&engine, t), Duration::from_micros(x), &r.clips)
            .expect("save");
        assert_eq!(h.t_us, t, "{name}: T is bound at the acceptance");
        let (a, b) = expected(t, x);
        println!("FROZEN {name}: T={t} X={x} -> {a}..={b}");
        let rep = h.wait(Duration::from_secs(120)).expect("report");
        println!("CASE {name}: {rep:?}");
        assert!(rep.failure.is_none(), "{name}: {rep:?}");
        assert_eq!(
            (rep.first_slot, rep.last_slot),
            (Some(a), Some(b)),
            "{name}"
        );
        out.push((name, t, x, rep));
    }
    for (name, t, x, rep) in &out {
        check_clip(&r, rep, name);
        let aud = check_audio(
            &r,
            rep.path.as_ref().expect("clip"),
            expected(*t, *x).0,
            *t,
            false,
            name,
        );
        assert_audio_clean(&aud, name);
    }
    // a range that has rotated out of the history is "history too short", not an export failure
    let gone = engine
        .request_save(
            accept_at(&engine, 5_000_000),
            Duration::from_secs(2),
            &r.clips,
        )
        .expect("save")
        .wait(Duration::from_secs(60))
        .expect("report");
    println!("GONE {gone:?}");
    assert_eq!(gone.cause, Cause::HistoryShort, "{gone:?}");
    assert_eq!(gone.failure.as_deref(), Some("history-gone"), "{gone:?}");
    assert!(gone.path.is_none());
    assert_eq!(engine.stats().encoder_starts, 1);
    engine.stop(Duration::from_secs(10));
}

/// K5: an incomplete buffer is reported with its real length and the cause; the clip starts at the first picture that exists.
#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn an_incomplete_history_gives_the_real_clip_and_says_why() {
    let r = rig("short-history", 40, ExportStrategy::Exact);
    let (engine, _ctl) = start(&r, 60 * 20);
    wait_until(&engine, 10.5);
    let t = 8_200_000;
    let h = engine
        .request_save(accept_at(&engine, t), Duration::from_secs(10), &r.clips)
        .expect("save");
    let rep = h.wait(Duration::from_secs(60)).expect("report");
    println!("SHORT {rep:?}");
    assert!(rep.failure.is_none(), "{rep:?}");
    assert!(!rep.complete && rep.cause == Cause::HistoryShort, "{rep:?}");
    // 0 <= n/60 < 8.2 -> pictures 0..=491
    assert_eq!(
        (rep.first_slot, rep.last_slot),
        (Some(0), Some(491)),
        "{rep:?}"
    );
    let frames = read_frames(
        &r.cfg.ffmpeg,
        rep.path.as_ref().expect("clip"),
        Some(&r.call_log),
    )
    .expect("decode");
    let seq = check_sequence(&frames);
    assert_eq!(
        (seq.first, seq.last, seq.frames),
        (Some(0), Some(491), 492),
        "{seq:?}"
    );
    let aud = check_audio(
        &r,
        rep.path.as_ref().expect("clip"),
        0,
        t,
        false,
        "short-history",
    );
    assert_audio_clean(&aud, "short-history");
    engine.stop(Duration::from_secs(10));
}

/// K5/K7: a fragment that never arrived (a gap): a range across it is never presented as continuous; a range beside it is exact.
#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn a_gap_in_the_history_is_never_stitched_into_a_continuous_looking_clip() {
    let r = rig("short-gap", 40, ExportStrategy::Exact);
    let (engine, _ctl) = start(&r, 60 * 40);
    engine.drop_fragment_for_test(20);
    wait_until(&engine, 36.5);
    let mut reps = Vec::new();
    for (name, t, x) in [
        ("before-the-gap", 19_500_000u64, 9_000_000u64),
        ("across-the-gap", 25_000_000, 10_000_000),
        ("after-the-gap", 33_000_000, 10_000_000),
    ] {
        let h = engine
            .request_save(accept_at(&engine, t), Duration::from_micros(x), &r.clips)
            .expect("save");
        let rep = h.wait(Duration::from_secs(120)).expect("report");
        println!("GAP {name}: T={t} X={x} {rep:?}");
        reps.push((name, t, x, rep));
    }
    let (_, t0, x0, before) = &reps[0];
    assert!(before.failure.is_none() && before.complete, "{before:?}");
    check_clip(&r, before, "before-the-gap");
    let _ = (t0, x0);
    let (_, _, _, across) = &reps[1];
    // the contract: either a failure that says so, or a clip that is explicitly incomplete and contains only pictures of one continuous run
    match &across.failure {
        Some(f) => println!("GAP across: failed as {f}"),
        None => {
            assert!(!across.complete, "{across:?}");
            let frames = read_frames(
                &r.cfg.ffmpeg,
                across.path.as_ref().expect("clip"),
                Some(&r.call_log),
            )
            .expect("decode");
            let seq = check_sequence(&frames);
            println!("GAP across: {seq:?}");
            assert_eq!(
                (seq.gaps, seq.repeats, seq.unreadable, seq.out_of_order),
                (0, 0, 0, 0),
                "{seq:?}"
            );
        }
    }
    let (_, _, _, after) = &reps[2];
    assert!(after.failure.is_none(), "{after:?}");
    check_clip(&r, after, "after-the-gap");
    engine.stop(Duration::from_secs(10));
}

/// K6: the loss of one audio track gives silence on that track only; the other two stay exact.
#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn a_lost_audio_track_is_silent_and_the_other_two_stay_exact() {
    let r = rig("short-silence", 40, ExportStrategy::Exact);
    let (engine, ctl) = start(&r, 60 * 40);
    wait_until(&engine, 20.0);
    ctl.silence_track(1);
    let silent_from = ctl.next_slot();
    wait_until(&engine, 31.5);
    let t = 30_000_000u64;
    let h = engine
        .request_save(accept_at(&engine, t), Duration::from_secs(15), &r.clips)
        .expect("save");
    let rep = h.wait(Duration::from_secs(120)).expect("report");
    println!("SILENCE {rep:?} (track 1 silent from slot {silent_from})");
    assert!(rep.failure.is_none(), "{rep:?}");
    check_clip(&r, &rep, "silence");
    let first = rep.first_slot.expect("first");
    let aud = check_audio(
        &r,
        rep.path.as_ref().expect("clip"),
        first,
        t,
        false,
        "silence",
    );
    for i in [0usize, 2] {
        assert_eq!(
            (aud[i].missing, aud[i].unidentified),
            (0, 0),
            "track {i}: {:?}",
            aud[i]
        );
        assert!(
            aud[i].offset_min == Some(0.0) && aud[i].offset_max == Some(0.0),
            "track {i}: {:?}",
            aud[i]
        );
    }
    // track 1: bursts up to the loss, none after it (the source was silent from slot `silent_from`)
    let last = aud[1].last_period.expect("bursts before the loss");
    assert!(
        last * 4800 < silent_from * 800 + 4800,
        "a burst after the loss: {:?}",
        aud[1]
    );
    assert!(aud[1].bursts >= 40, "{:?}", aud[1]);
    engine.stop(Duration::from_secs(10));
}

/// K4 with the exact strategy: a second save starts while the first still holds its pins (including the fragment before the range), rotation goes on
/// around them, then everything is released.
#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn exact_saves_overlap_under_pins_and_rotation_keeps_working() {
    let r = rig("exact-pins", 20, ExportStrategy::Exact);
    let (engine, _ctl) = start(&r, 60 * 56);
    wait_until(&engine, 22.0);
    engine.set_export_delay_for_test(Duration::from_secs(9));
    let h1 = engine
        .request_save(Instant::now(), Duration::from_secs(10), &r.clips)
        .expect("save 1");
    wait_until(&engine, 26.0);
    let during = engine.stats();
    println!("PINS during {during:?}");
    assert!(
        during.pinned_segments >= 10,
        "the range and its pre-roll are pinned: {during:?}"
    );
    let h2 = engine
        .request_save(Instant::now(), Duration::from_secs(10), &r.clips)
        .expect("save 2 while the first holds its pins");
    let rep1 = h1.wait(Duration::from_secs(120)).expect("report 1");
    let rep2 = h2.wait(Duration::from_secs(120)).expect("report 2");
    println!("PINS R1 {rep1:?}\nPINS R2 {rep2:?}");
    for (k, rep) in [&rep1, &rep2].into_iter().enumerate() {
        check_clip(&r, rep, &format!("pins{k}"));
        let a = check_audio(
            &r,
            rep.path.as_ref().expect("clip"),
            rep.first_slot.expect("first"),
            rep.t_us,
            false,
            &format!("pins{k}"),
        );
        assert_audio_clean(&a, &format!("pins{k}"));
    }
    assert!(rep2.clip_from_us > rep1.clip_from_us && rep2.t_us > rep1.t_us);
    wait_until(&engine, 44.0);
    let after = engine.stats();
    assert_eq!(after.pinned_segments, 0, "nothing stays pinned: {after:?}");
    assert_eq!(after.active_saves, 0);
    assert!(after.segments <= 23, "rotation resumed: {after:?}");
    assert_eq!(after.encoder_starts, 1);
    engine.stop(Duration::from_secs(10));
}

fn log_call(r: &Rig, tag: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&r.call_log)
    {
        let _ = writeln!(f, "{{\"engine_call\":0,\"tag\":\"{tag}\"}}");
    }
}

/// PSNR (average, minimum over the pictures) of the pictures both clips have, `skip` pictures of `a` being before the first of `b`.
fn psnr(r: &Rig, a: &std::path::Path, b: &std::path::Path, skip: u64, frames: u64) -> (f64, f64) {
    log_call(r, "psnr");
    // a relative name in the clip's own folder: a drive letter has no safe spelling inside a filter graph
    let dir = a.parent().expect("dir").to_path_buf();
    let stats_name = format!("psnr-{frames}-{skip}.txt");
    let stats = dir.join(&stats_name);
    let fc = format!(
        "[0:v]trim=start_frame={skip}:end_frame={},setpts=PTS-STARTPTS[a];[1:v]trim=end_frame={frames},setpts=PTS-STARTPTS[b];[a][b]psnr=stats_file={}",
        skip + frames,
        stats_name
    );
    let out = std::process::Command::new(&r.cfg.ffmpeg)
        .current_dir(&dir)
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(a)
        .arg("-i")
        .arg(b)
        .args(["-filter_complex", &fc, "-f", "null", "-"])
        .output()
        .expect("psnr");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = std::fs::read_to_string(&stats).expect("stats");
    let _ = std::fs::remove_file(&stats);
    let (mut sum, mut min, mut n) = (0.0, f64::MAX, 0u32);
    for l in text.lines() {
        if let Some(v) = l.split("psnr_avg:").nth(1) {
            let v: f64 = v
                .split_whitespace()
                .next()
                .and_then(|t| t.parse().ok())
                .unwrap_or(f64::INFINITY);
            let v = v.min(100.0);
            sum += v;
            min = min.min(v);
            n += 1;
        }
    }
    (sum / f64::from(n.max(1)), min)
}

/// The strategies on the SAME material and the SAME accepted moment: the reference (full re-encode), the exact path and the diagnostic whole fragments.
#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn the_three_strategies_on_the_same_material_cost_and_quality() {
    let r = rig("strategies", 60, ExportStrategy::Exact);
    let (engine, _ctl) = start(&r, 60 * 80);
    wait_until(&engine, 66.0);
    let t = 62_437_500u64; // between two pictures, inside a fragment
    let x = 30_000_000u64;
    let (a, b) = expected(t, x);
    println!("FROZEN strategies: T={t} X={x} -> {a}..={b}");
    let mut res = Vec::new();
    for (name, s) in [
        ("S0-full-reencode", ExportStrategy::FullReencode),
        ("S2-exact", ExportStrategy::Exact),
        ("S1-whole-fragments", ExportStrategy::WholeFragments),
    ] {
        engine.set_strategy_for_test(s);
        let rep = engine
            .request_save(accept_at(&engine, t), Duration::from_micros(x), &r.clips)
            .expect("save")
            .wait(Duration::from_secs(300))
            .expect("report");
        println!("STRAT {name}: {rep:?}");
        assert!(rep.failure.is_none(), "{name}: {rep:?}");
        res.push((name, rep));
    }
    let mut ranges = Vec::new();
    for (name, rep) in &res {
        let path = rep.path.clone().expect("clip");
        let frames = read_frames(&r.cfg.ffmpeg, &path, Some(&r.call_log)).expect("decode");
        let seq = check_sequence(&frames);
        println!(
            "STRAT {name}: decoded {seq:?}; {} bytes; export {} ms; ready {} ms; {} child processes",
            rep.bytes, rep.export_ms, rep.ready_ms, rep.processes
        );
        assert_eq!(
            (seq.gaps, seq.repeats, seq.unreadable, seq.out_of_order),
            (0, 0, 0, 0),
            "{name}"
        );
        if *name != "S1-whole-fragments" {
            assert_eq!(
                (seq.first.map(u64::from), seq.last.map(u64::from)),
                (Some(a), Some(b)),
                "{name}"
            );
        }
        let first = seq.first.map(u64::from).expect("first");
        ranges.push((first, seq.last.map(u64::from).expect("last")));
        let aud = check_audio_report(&r, &path, first, rep.t_us, name);
        let _ = aud;
    }
    // quality: the boundary pictures of the exact clip are a second generation, the copied middle is the buffer's own bytes; compare with the whole-fragment copy
    let exact = res[1].1.path.clone().expect("exact");
    let whole = res[2].1.path.clone().expect("whole");
    let full = res[0].1.path.clone().expect("full");
    let (wf, wl) = ranges[2];
    let overlap = wl - wf + 1;
    let (avg_e, min_e) = psnr(&r, &exact, &whole, wf - a, overlap);
    let (avg_f, min_f) = psnr(&r, &full, &whole, wf - a, overlap);
    println!(
        "PSNR exact vs whole-fragment copy over {overlap} pictures: avg {avg_e:.2} dB, min {min_e:.2} dB"
    );
    println!(
        "PSNR full re-encode vs whole-fragment copy over {overlap} pictures: avg {avg_f:.2} dB, min {min_f:.2} dB"
    );
    assert_eq!(engine.stats().encoder_starts, 1);
    engine.stop(Duration::from_secs(10));
}

/// Like `check_audio`, but only reports (the diagnostic strategy has no sample-exact audio contract).
fn check_audio_report(
    r: &Rig,
    path: &std::path::Path,
    first_pic: u64,
    t_us: u64,
    label: &str,
) -> Vec<TrackAudio> {
    let dir = path.parent().expect("dir");
    let pcm = decode_audio(&r.cfg.ffmpeg, path, 3, dir, false, Some(&r.call_log)).expect("audio");
    let end_idx = ((t_us * 48).div_ceil(1000) as i64 - (first_pic * 800) as i64).max(0) as usize;
    let out: Vec<TrackAudio> = pcm
        .iter()
        .enumerate()
        .map(|(i, p)| analyse_track(p, i, first_pic * 800, 0))
        .collect();
    for (i, t) in out.iter().enumerate() {
        println!(
            "{label}: audio track {i}: {} decoded samples (video-time end {end_idx}); offsets {:?}..{:?} samples, drift {:?} ms/min, missing {}, unidentified {}, partials {:?}",
            pcm[i].len(),
            t.offset_min,
            t.offset_max,
            t.drift_ms_per_min,
            t.missing,
            t.unidentified,
            t.partials
        );
    }
    out
}

/// Diagnostic: PSNR of two finished clips named by the environment (MF_PSNR_A, MF_PSNR_B, MF_PSNR_SKIP, MF_PSNR_FRAMES).
#[test]
#[ignore = "diagnostic of existing clips"]
fn psnr_of_two_finished_clips() {
    let (Ok(a), Ok(b), Ok(skip), Ok(frames)) = (
        std::env::var("MF_PSNR_A"),
        std::env::var("MF_PSNR_B"),
        std::env::var("MF_PSNR_SKIP"),
        std::env::var("MF_PSNR_FRAMES"),
    ) else {
        return;
    };
    let r = rig("psnr-diag", 10, ExportStrategy::Exact);
    let (avg, min) = psnr(
        &r,
        std::path::Path::new(&a),
        std::path::Path::new(&b),
        skip.parse().expect("skip"),
        frames.parse().expect("frames"),
    );
    println!("PSNRDIAG avg {avg:.2} dB min {min:.2} dB over {frames} pictures");
}

/// K5: the source is lost: the history that was recorded can still be saved exactly, the missing tail is reported and nothing after the loss is invented.
#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn a_lost_source_gives_an_exact_incomplete_clip_that_says_the_tail_is_missing() {
    let r = rig("short-lost", 30, ExportStrategy::Exact);
    let (engine, ctl) = start(&r, 60 * 60);
    wait_until(&engine, 14.0);
    ctl.lose_at(60 * 15 + 30);
    wait_until(&engine, 17.0);
    assert!(
        matches!(engine.state(), replay_engine::EngineState::SourceLost(_)),
        "{:?}",
        engine.state()
    );
    let rep = engine
        .request_save(Instant::now(), Duration::from_secs(12), &r.clips)
        .expect("save after the loss")
        .wait(Duration::from_secs(60))
        .expect("report");
    println!("LOSTX {rep:?}");
    assert!(rep.failure.is_none(), "{rep:?}");
    assert!(
        !rep.complete && rep.cause == Cause::TailNotArrived,
        "{rep:?}"
    );
    let frames = read_frames(
        &r.cfg.ffmpeg,
        rep.path.as_ref().expect("clip"),
        Some(&r.call_log),
    )
    .expect("decode");
    let seq = check_sequence(&frames);
    println!("LOSTX decoded {seq:?}");
    // the last picture that was generated is 929 (the source was lost when slot 930 would have been made)
    assert_eq!(seq.last, Some(929), "{seq:?}");
    assert_eq!(
        (seq.gaps, seq.repeats, seq.unreadable, seq.out_of_order),
        (0, 0, 0, 0)
    );
    let stop = engine.stop(Duration::from_secs(10));
    assert_eq!(stop.leftover_files, 0);
}

/// Where the time of a long exact save goes: a 100 s clip from a 120 s history, stage by stage.
#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn the_stages_of_a_hundred_second_exact_save() {
    let r = rig("stages", 120, ExportStrategy::Exact);
    let (engine, _ctl) = start(&r, 60 * 135);
    wait_until(&engine, 112.0);
    let rep = engine
        .request_save(
            accept_at(&engine, 110_250_000),
            Duration::from_secs(100),
            &r.clips,
        )
        .expect("save")
        .wait(Duration::from_secs(300))
        .expect("report");
    println!("STAGES {rep:?}");
    for e in engine.events().iter().filter(|e| e.starts_with("stage ")) {
        println!("STAGE {e}");
    }
    assert!(rep.failure.is_none(), "{rep:?}");
    check_clip(&r, &rep, "stages");
    engine.stop(Duration::from_secs(10));
}
