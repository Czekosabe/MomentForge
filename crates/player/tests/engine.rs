//! Engine tests with deterministic doubles (no device, no media backend). Real-time: every test plays for a short, bounded time.
//! The simulated device records exactly what it PLAYED, and every tone is position-coded (see `sim`), so the tests can prove WHICH media position
//! reached the device and in which order.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use player::model::{Binding, CH, HNS_PER_S, RATE, TrackInfo, frame_of, hns_of};
use player::sim::{
    SEGMENT_FRAMES, SilentOutput, SimHandle, SimOutput, TONE_AMPLITUDE, ToneFaults, ToneSource,
    detect_segment,
};
use player::{Engine, EngineCfg, EngineState, Event, TrackSlot, TrackSource, TrackStatus};

fn info(i: usize) -> TrackInfo {
    TrackInfo {
        ordinal: i,
        container_track_id: i as u64 + 2,
        name: None,
        codec: "aac".into(),
        channels: 2,
        sample_rate: 48_000,
        language: None,
        binding: Binding::Verified("test".into()),
    }
}

fn slot(i: usize, src: ToneSource) -> TrackSlot {
    TrackSlot {
        info: info(i),
        source: Ok(Box::new(src) as Box<dyn TrackSource>),
    }
}

fn tones(n: usize, total_s: u64) -> Vec<TrackSlot> {
    (0..n)
        .map(|i| slot(i, ToneSource::new(i, total_s * u64::from(RATE), 0, 1024)))
        .collect()
}

fn cfg(duration_s: u64) -> EngineCfg {
    EngineCfg {
        duration: hns_of(duration_s * u64::from(RATE)),
        ..EngineCfg::default()
    }
}

fn wait_until(limit: Duration, mut f: impl FnMut() -> bool) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < limit {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    f()
}

/// Segment detected in each whole 100 ms window of the played samples `[from..]`.
fn windows(h: &SimHandle, from: usize, k: usize) -> Vec<Option<usize>> {
    h.with(|s| {
        let rest = &s.played[from.min(s.played.len())..];
        let seg = SEGMENT_FRAMES as usize * CH;
        (0..rest.len() / seg)
            .map(|i| detect_segment(&rest[i * seg..(i + 1) * seg], k))
            .collect()
    })
    .unwrap_or_default()
}

fn amplitude_after(h: &SimHandle, from: usize, hz: f32) -> f32 {
    h.with(|s| {
        let w = &s.played[from..from + SEGMENT_FRAMES as usize * CH];
        player::mixer::goertzel_hann(w, hz)
    })
    .unwrap_or(0.0)
}

#[test]
fn playing_advances_the_position_with_the_device_and_the_tones_arrive_in_order() {
    let (out, h) = SimOutput::new(30);
    let e = Engine::start(tones(2, 5), Box::new(out), 0, cfg(5)).unwrap();
    assert_eq!(e.snapshot().state, EngineState::Paused);
    assert_eq!(e.position(), 0, "paused at the start");
    e.play();
    assert!(wait_until(Duration::from_millis(1800), || e.position() > HNS_PER_S));
    let mut last = 0;
    for _ in 0..20 {
        let p = e.position();
        assert!(p >= last, "position went backwards: {p} < {last}");
        last = p;
        std::thread::sleep(Duration::from_millis(10));
    }
    let p = e.position();
    assert!(
        p > HNS_PER_S && p < 2 * HNS_PER_S,
        "position {p} not near the elapsed time"
    );
    let w0 = windows(&h, 0, 0);
    let w1 = windows(&h, 0, 1);
    assert!(w0.len() >= 8, "only {} windows", w0.len());
    for (n, (a, b)) in w0.iter().zip(&w1).enumerate() {
        assert_eq!(*a, Some(n % 8), "track 0 window {n}");
        assert_eq!(*b, Some(n % 8), "track 1 window {n}");
    }
    let s = e.snapshot();
    assert_eq!(s.clipped, 0);
    assert!(s.tracks.iter().all(|t| t.underruns == 0), "{:?}", s.tracks);
    let r = e.shutdown(Duration::from_secs(2));
    assert_eq!(r.detached, 0, "{r:?}");
}

#[test]
fn pause_freezes_the_position_and_resume_continues_without_skipping() {
    let (out, h) = SimOutput::new(30);
    let e = Engine::start(tones(1, 6), Box::new(out), 0, cfg(6)).unwrap();
    e.play();
    assert!(wait_until(Duration::from_millis(1500), || e.position()
        > HNS_PER_S * 6 / 10));
    e.pause();
    std::thread::sleep(Duration::from_millis(60));
    let p1 = e.position();
    std::thread::sleep(Duration::from_millis(400));
    let p2 = e.position();
    assert_eq!(p1, p2, "a paused clock must not advance");
    assert_eq!(e.snapshot().state, EngineState::Paused);
    e.play();
    assert!(wait_until(Duration::from_millis(1500), || e.position()
        > p2 + HNS_PER_S / 2));
    let w = windows(&h, 0, 0);
    assert!(w.len() >= 10);
    for (n, s) in w.iter().enumerate() {
        assert_eq!(
            *s,
            Some(n % 8),
            "window {n} after pause/resume: skipped or repeated audio"
        );
    }
    e.shutdown(Duration::from_secs(2));
}

#[test]
fn seek_while_playing_delivers_no_stale_audio_after_the_device_reset() {
    let (out, h) = SimOutput::new(30);
    let e = Engine::start(tones(3, 20), Box::new(out), 0, cfg(20)).unwrap();
    e.play();
    assert!(wait_until(Duration::from_millis(1500), || e.position() > HNS_PER_S / 2));
    let g0 = e.snapshot().generation;
    e.seek(hns_of(SEGMENT_FRAMES * 20)); // 2.0 s = segment 20
    assert_eq!(e.snapshot().generation, g0 + 1);
    let p = e.position();
    assert!(
        (p - 2 * HNS_PER_S).abs() < HNS_PER_S / 20,
        "position right after the seek must be the target, got {p}"
    );
    assert!(wait_until(Duration::from_millis(2500), || {
        e.position() >= 2 * HNS_PER_S + 7 * HNS_PER_S / 10
    }));
    let mark = h.with(|s| *s.reset_marks.last().unwrap()).unwrap();
    for k in 0..3 {
        let w = windows(&h, mark, k);
        assert!(w.len() >= 5);
        for (n, s) in w.iter().take(5).enumerate() {
            assert_eq!(
                *s,
                Some((20 + n) % 8),
                "track {k} window {n} after the seek (stale audio would show the old segment)"
            );
        }
    }
    assert!(
        e.position() >= 2 * HNS_PER_S,
        "position must follow the new generation"
    );
    e.shutdown(Duration::from_secs(2));
}

#[test]
fn rapid_seeks_are_superseded_and_only_the_last_one_is_heard() {
    let (out, h) = SimOutput::new(30);
    let e = Engine::start(tones(2, 30), Box::new(out), 0, cfg(30)).unwrap();
    e.play();
    std::thread::sleep(Duration::from_millis(200));
    for t in [3u64, 9, 5, 12, 7, 17] {
        e.seek(hns_of(SEGMENT_FRAMES * t * 10)); // t seconds
        std::thread::sleep(Duration::from_millis(3));
    }
    let last_seg = 170u64; // 17 s
    // wait on the POSITION of the newest generation: the reset mark of a superseded generation must not satisfy the wait
    assert!(wait_until(Duration::from_millis(3500), || {
        e.position() >= hns_of(SEGMENT_FRAMES * 170) + HNS_PER_S / 2
    }));
    let mark = h.with(|s| *s.reset_marks.last().unwrap()).unwrap();
    let w = windows(&h, mark, 0);
    let marks = h.with(|s| (s.reset_marks.clone(), s.played.len())).unwrap();
    assert_eq!(
        w[0],
        Some((last_seg % 8) as usize),
        "windows {:?}, marks/len {:?}, tracks {:?}",
        &w[..w.len().min(8)],
        marks,
        e.snapshot()
            .tracks
            .iter()
            .map(|t| (t.underruns, t.dropped_frames, t.first_ts))
            .collect::<Vec<_>>()
    );
    assert_eq!(w[1], Some(((last_seg + 1) % 8) as usize));
    e.shutdown(Duration::from_secs(2));
}

#[test]
fn track_offsets_are_preserved_on_the_common_time_axis() {
    let (out, h) = SimOutput::new(30);
    let slots = vec![
        slot(0, ToneSource::new(0, 5 * u64::from(RATE), 0, 1024)),
        // track 1 starts 0.5 s late
        slot(1, ToneSource::new(1, 5 * u64::from(RATE), 24_000, 1024)),
    ];
    let e = Engine::start(slots, Box::new(out), 0, cfg(5)).unwrap();
    e.play();
    assert!(wait_until(Duration::from_millis(2500), || h
        .with(|s| s.played.len() > 4800 * CH * 8)
        .unwrap_or(false)));
    let w0 = windows(&h, 0, 0);
    let w1 = windows(&h, 0, 1);
    for (n, (a, b)) in w0.iter().zip(&w1).enumerate().take(8) {
        assert_eq!(*a, Some(n % 8), "track 0 window {n}");
        if n < 5 {
            assert_eq!(*b, None, "track 1 must still be silent in window {n}");
        } else {
            assert_eq!(
                *b,
                Some(n % 8),
                "track 1 enters at 0.5 s with the right position code (window {n})"
            );
        }
    }
    e.shutdown(Duration::from_secs(2));
}

#[test]
fn mute_gain_and_master_are_independent_and_do_not_clip() {
    let (out, h) = SimOutput::new(30);
    let e = Engine::start(tones(2, 10), Box::new(out), 0, cfg(10)).unwrap();
    e.play();
    std::thread::sleep(Duration::from_millis(500));
    e.set_muted(1, true);
    e.set_gain(0, 0.5);
    std::thread::sleep(Duration::from_millis(700));
    // analyse a whole 100 ms segment that starts on a segment boundary inside the already played part
    let seg_samples = SEGMENT_FRAMES as usize * CH;
    let len = h.with(|s| s.played.len()).unwrap();
    let aligned = (len - 2 * seg_samples).div_ceil(seg_samples) * seg_samples;
    let seg = (aligned / seg_samples) % 8;
    let hz0 = 300.0 + 25.0 * seg as f32;
    let hz1 = 500.0 + 25.0 * seg as f32;
    let a0 = amplitude_after(&h, aligned, hz0);
    let a1 = amplitude_after(&h, aligned, hz1);
    assert!(
        (a0 - TONE_AMPLITUDE * 0.5).abs() < 0.008,
        "gain 0.5 -> {a0}"
    );
    assert!(a1 < 0.006, "muted track leaked {a1}");
    e.set_master_muted(true);
    std::thread::sleep(Duration::from_millis(500));
    let len = h.with(|s| s.played.len()).unwrap();
    let from = len - seg_samples;
    let silent = h
        .with(|s| s.played[from..].iter().all(|v| v.abs() < 1e-4))
        .unwrap();
    assert!(silent, "master mute must silence the output");
    assert_eq!(e.snapshot().clipped, 0);
    let s = e.snapshot();
    assert!(s.tracks[1].muted && !s.tracks[0].muted && s.master_muted);
    e.shutdown(Duration::from_secs(2));
}

#[test]
fn output_failure_degrades_to_silent_playback_at_the_same_position() {
    let (out, h) = SimOutput::new(30);
    h.with(|s| s.fail_write_from = Some(30));
    let e = Engine::start(tones(1, 10), Box::new(out), 0, cfg(10)).unwrap();
    e.play();
    assert!(wait_until(Duration::from_millis(3000), || e
        .snapshot()
        .output_degraded));
    let p1 = e.position();
    assert!(p1 > 0, "position at the failure");
    std::thread::sleep(Duration::from_millis(500));
    let p2 = e.position();
    assert!(
        p2 > p1 + HNS_PER_S / 4,
        "playback must continue silently: {p1} -> {p2}"
    );
    assert!(p2 < p1 + 2 * HNS_PER_S, "and not run away: {p1} -> {p2}");
    assert!(
        e.poll_events()
            .iter()
            .any(|v| matches!(v, Event::DeviceFailed(_)))
    );
    assert_eq!(e.snapshot().state, EngineState::Playing);
    e.shutdown(Duration::from_secs(2));
}

#[test]
fn a_failing_track_is_contained_and_the_others_keep_playing() {
    let (out, h) = SimOutput::new(30);
    let faults = ToneFaults {
        fail_from_read: Some(8),
        ..ToneFaults::default()
    };
    let slots = vec![
        slot(0, ToneSource::new(0, 5 * u64::from(RATE), 0, 1024)),
        slot(
            1,
            ToneSource::new(1, 5 * u64::from(RATE), 0, 1024).with_faults(faults),
        ),
        TrackSlot {
            info: info(2),
            source: Err("kodek nieobsługiwany".into()),
        },
    ];
    let e = Engine::start(slots, Box::new(out), 0, cfg(5)).unwrap();
    assert_eq!(
        e.snapshot().tracks[2].status,
        TrackStatus::Failed("kodek nieobsługiwany".into()),
        "an unavailable track is visible and explained from the start"
    );
    e.play();
    assert!(wait_until(Duration::from_millis(2500), || matches!(
        e.snapshot().tracks[1].status,
        TrackStatus::Failed(_)
    )));
    assert!(wait_until(Duration::from_millis(2500), || h
        .with(|s| s.played.len() > 4800 * CH * 15)
        .unwrap_or(false)));
    let w0 = windows(&h, 0, 0);
    for (n, s) in w0.iter().enumerate() {
        assert_eq!(*s, Some(n % 8), "track 0 must be unaffected (window {n})");
    }
    assert!(
        e.poll_events()
            .iter()
            .any(|v| matches!(v, Event::TrackFailed(1, _)))
    );
    e.shutdown(Duration::from_secs(2));
}

#[test]
fn a_hung_read_is_reported_as_stalled_and_shutdown_stays_bounded() {
    let (out, h) = SimOutput::new(30);
    let hang = Arc::new(AtomicBool::new(true));
    let faults = ToneFaults {
        hang_from_read: Some(6),
        hang_flag: Some(Arc::clone(&hang)),
        ..ToneFaults::default()
    };
    let slots = vec![
        slot(0, ToneSource::new(0, 20 * u64::from(RATE), 0, 1024)),
        slot(
            1,
            ToneSource::new(1, 20 * u64::from(RATE), 0, 1024).with_faults(faults),
        ),
    ];
    let c = EngineCfg {
        read_timeout_ms: 300,
        duration: hns_of(20 * u64::from(RATE)),
        ..EngineCfg::default()
    };
    let e = Engine::start(slots, Box::new(out), 0, c).unwrap();
    e.play();
    assert!(wait_until(Duration::from_millis(3000), || e
        .snapshot()
        .tracks[1]
        .status
        == TrackStatus::Stalled));
    assert!(
        e.poll_events()
            .iter()
            .any(|v| matches!(v, Event::TrackStalled(1)))
    );
    // the healthy track keeps playing while the other one is hung
    let before = h.with(|s| s.played.len()).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let after = h.with(|s| s.played.len()).unwrap();
    assert!(
        after > before + 4800 * CH,
        "playback stalled with a hung track"
    );
    // a seek while a track is hung must not hang the engine either
    e.seek(HNS_PER_S * 3);
    std::thread::sleep(Duration::from_millis(300));
    let t0 = Instant::now();
    let r = e.shutdown(Duration::from_millis(600));
    assert!(
        t0.elapsed() < Duration::from_millis(2500),
        "shutdown was not bounded: {r:?}"
    );
    assert_eq!(
        r.detached, 1,
        "the thread blocked in the native call is detached and counted: {r:?}"
    );
    hang.store(false, std::sync::atomic::Ordering::SeqCst); // release it so the test process ends cleanly
    std::thread::sleep(Duration::from_millis(100));
}

#[test]
fn the_end_of_the_clip_is_played_out_reported_and_play_restarts_from_the_beginning() {
    let (out, _h) = SimOutput::new(10);
    let e = Engine::start(tones(1, 1), Box::new(out), 0, cfg(1)).unwrap();
    e.play();
    assert!(wait_until(Duration::from_millis(3000), || e
        .snapshot()
        .state
        == EngineState::Ended));
    assert!(e.poll_events().iter().any(|v| matches!(v, Event::Ended)));
    let p = e.position();
    assert!(
        (p - HNS_PER_S).abs() < HNS_PER_S / 20,
        "the position reaches the end of the clip, got {p}"
    );
    e.play(); // after the end, play starts again from the beginning
    std::thread::sleep(Duration::from_millis(150));
    assert!(e.position() < HNS_PER_S / 2);
    assert_ne!(e.snapshot().state, EngineState::Ended);
    e.shutdown(Duration::from_secs(2));
}

#[test]
fn the_number_of_tracks_has_an_explicit_resource_limit_not_an_arbitrary_small_one() {
    // 24 tracks (more than 8) play fine ...
    let (out, _h) = SimOutput::new(5);
    let e = Engine::start(tones(24, 2), Box::new(out), 0, cfg(2)).unwrap();
    assert_eq!(e.tracks().len(), 24);
    e.shutdown(Duration::from_secs(2));
    // ... and the hard limit is reported as an error
    let c = EngineCfg {
        max_tracks: 4,
        ..EngineCfg::default()
    };
    let err = Engine::start(tones(5, 1), Box::new(SilentOutput::new()), 0, c).unwrap_err();
    assert!(err.contains("limit"), "{err}");
}

#[test]
fn a_slow_decoder_causes_counted_underruns_but_never_shifts_the_track_in_time() {
    let (out, h) = SimOutput::new(30);
    // 30 ms to produce 1024 frames (21.3 ms of audio): permanently slower than real time
    let faults = ToneFaults {
        read_delay: Some(Duration::from_millis(30)),
        ..ToneFaults::default()
    };
    let slots = vec![
        slot(0, ToneSource::new(0, 20 * u64::from(RATE), 0, 1024)),
        slot(
            1,
            ToneSource::new(1, 20 * u64::from(RATE), 0, 1024).with_faults(faults),
        ),
    ];
    let e = Engine::start(slots, Box::new(out), 0, cfg(20)).unwrap();
    e.play();
    assert!(wait_until(Duration::from_millis(4500), || h
        .with(|s| s.played.len() > 4800 * CH * 30)
        .unwrap_or(false)));
    let snap = e.snapshot();
    assert!(
        snap.tracks[1].underruns > 0,
        "the slow track must be counted as under-running"
    );
    assert_eq!(snap.tracks[0].underruns, 0);
    // wherever the slow track is audible, it carries the code of the position it is heard at
    let w1 = windows(&h, 0, 1);
    let mut audible = 0;
    for (n, s) in w1.iter().enumerate() {
        if let Some(seg) = s {
            audible += 1;
            assert_eq!(*seg, n % 8, "slow track slipped in time at window {n}");
        }
    }
    assert!(audible > 0, "the slow track was never audible");
    assert!(
        snap.tracks[1].dropped_frames > 0,
        "missed frames are discarded to stay aligned"
    );
    e.shutdown(Duration::from_secs(2));
}

#[test]
fn seeking_while_paused_moves_the_position_and_playback_starts_there() {
    let (out, h) = SimOutput::new(30);
    let e = Engine::start(tones(1, 20), Box::new(out), 0, cfg(20)).unwrap();
    e.seek(hns_of(SEGMENT_FRAMES * 50)); // 5.0 s
    assert_eq!(e.position(), 5 * HNS_PER_S);
    assert_eq!(e.snapshot().state, EngineState::Paused);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        h.with(|s| s.played.len()).unwrap(),
        0,
        "nothing plays while paused"
    );
    e.play();
    assert!(wait_until(Duration::from_millis(2000), || h
        .with(|s| s.played.len() > 4800 * CH * 3)
        .unwrap_or(false)));
    let mark = h.with(|s| *s.reset_marks.last().unwrap()).unwrap();
    let w = windows(&h, mark, 0);
    assert_eq!(w[0], Some(50 % 8));
    assert_eq!(frame_of(HNS_PER_S * 5), 240_000);
    e.shutdown(Duration::from_secs(2));
}

#[test]
fn position_matches_the_frames_the_device_really_consumed() {
    let (out, h) = SimOutput::new(30);
    let e = Engine::start(tones(2, 10), Box::new(out), 0, cfg(10)).unwrap();
    e.play();
    std::thread::sleep(Duration::from_millis(300));
    let mut diffs = Vec::new();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(1500) {
        let consumed = h
            .with(|s| (s.played.len() - s.reset_marks.last().copied().unwrap_or(0)) / CH)
            .unwrap() as f64
            / f64::from(RATE);
        diffs.push((e.position() as f64 / HNS_PER_S as f64 - consumed) * 1e3);
        std::thread::sleep(Duration::from_millis(15));
    }
    let mut abs: Vec<f64> = diffs.iter().map(|d| d.abs()).collect();
    abs.sort_by(f64::total_cmp);
    let p95 = abs[(abs.len() - 1) * 95 / 100];
    assert!(diffs.len() > 50);
    assert!(
        p95 <= 30.0,
        "position vs consumed frames: p95 {p95:.1} ms (extrapolation cap is 25 ms)"
    );
    e.shutdown(Duration::from_secs(2));
}
