//! L-240 (Task 031): spectral effect of placement events on ONE track, measured with the same analysis as the finished-file check
//! (`analysis::level_dbfs`: Hann-windowed Goertzel, 100 ms windows, per channel). Every sample here comes from a single simulated source, so any energy
//! in the bands of the other roles is SPLATTER of the track's own signal (broadband energy of a cut), never crosstalk of a foreign source: no other
//! source exists in these tests. Crosstalk of real foreign sources is checked by the multi-track scenarios of `mf-audio-drive` (ab, abc, sim-*).
//!
//! The source runs on its own clock (`ppm`): a fast clock makes the placer DROP overlaps (negative correction), a slow one INSERT gaps (positive
//! correction), one event about every `tolerance / (ppm * 1e-6)` frames.

use audio_capture_win::analysis::{ROLE_HZ, level_dbfs};
use recording_core::audio::{AudioPacket, DEFAULT_TOLERANCE_FRAMES, Placer, RATE, Segment};

const WIN: usize = 4800;
const HOLD_FRAMES: u64 = 24_000;

#[derive(Clone, Copy)]
struct Tone {
    hz: f64,
    /// amplitude in i16 units
    amp: f64,
    /// phase of the tone at source frame 0 (radians)
    phase: f64,
    /// right channel in opposite phase to the left one
    anti_phase: bool,
}

fn tone_at(t: Tone, s: u64) -> (i16, i16) {
    let v =
        t.amp * (t.phase + 2.0 * std::f64::consts::PI * t.hz * s as f64 / f64::from(RATE)).sin();
    let l = v.round() as i16;
    (l, if t.anti_phase { l.saturating_neg() } else { l })
}

/// Feeds `seconds` of the tone through `pl` in packets of `pkt` frames from a source whose clock runs `ppm` fast; returns the finished track (stereo, f32).
fn render(pl: Placer, t: Tone, ppm: f64, seconds: f64, pkt: u32) -> (Vec<f32>, Vec<f32>, Placer) {
    render_with(pl, t, ppm, 0, 0, seconds, pkt)
}

/// Like [`render`], and every `every` packets the time stamps jump by `step` frames (> 0: the source seems late = a gap of `step` frames; < 0: an
/// overlap of `-step` frames); the source stream itself stays continuous.
fn render_with(
    mut pl: Placer,
    t: Tone,
    ppm: f64,
    step: i64,
    every: u64,
    seconds: f64,
    pkt: u32,
) -> (Vec<f32>, Vec<f32>, Placer) {
    let total = (seconds * f64::from(RATE)) as u64;
    let mut out: Vec<i16> = Vec::new();
    let take = |segs: Vec<Segment>, out: &mut Vec<i16>| {
        for s in segs {
            match s {
                Segment::Data(v) => out.extend_from_slice(&v),
                Segment::Silence(n) => out.extend(std::iter::repeat_n(0i16, n as usize * 2)),
            }
        }
    };
    let mut s = 0u64;
    let (mut offset, mut k_pkt) = (0i64, 0u64);
    while pl.end() < total {
        if every > 0 && k_pkt > 0 && k_pkt % every == 0 {
            offset += step;
        }
        k_pkt += 1;
        let mut samples = Vec::with_capacity(pkt as usize * 2);
        for k in 0..u64::from(pkt) {
            let (l, r) = tone_at(t, s + k);
            samples.push(l);
            samples.push(r);
        }
        let at_ns = ((s as f64 / (f64::from(RATE) * (1.0 + ppm * 1e-6))
            + offset as f64 / f64::from(RATE))
            * 1e9)
            .round() as i128;
        pl.place(
            AudioPacket {
                frames: pkt,
                samples,
                at: None,
                device_position: s,
                ..AudioPacket::default()
            },
            Some(at_ns),
        );
        let lim = pl.end().saturating_sub(HOLD_FRAMES);
        take(pl.take_ready(lim), &mut out);
        s += u64::from(pkt);
    }
    take(pl.finish(total), &mut out);
    let l = out
        .iter()
        .step_by(2)
        .map(|v| f32::from(*v) / 32768.0)
        .collect();
    let r = out
        .iter()
        .skip(1)
        .step_by(2)
        .map(|v| f32::from(*v) / 32768.0)
        .collect();
    (l, r, pl)
}

/// (reference level of the tone's own role = 90th percentile over the windows, highest level of any OTHER role over all windows), dBFS, both channels.
fn levels(l: &[f32], r: &[f32], own_hz: f64) -> (f64, f64) {
    let mut own = Vec::new();
    let mut foreign = -200.0f64;
    for ch in [l, r] {
        for w in ch.as_chunks::<WIN>().0 {
            own.push(level_dbfs(w, own_hz));
            for (_, hz) in ROLE_HZ {
                if (hz - own_hz).abs() > 1.0 {
                    foreign = foreign.max(level_dbfs(w, hz));
                }
            }
        }
    }
    own.sort_by(f64::total_cmp);
    (own[own.len() * 9 / 10], foreign)
}

/// The worst (highest) foreign level relative to the reference over several phases of the cut.
fn worst_splatter_db(make: &dyn Fn() -> Placer, ppm: f64, anti_phase: bool) -> f64 {
    worst_splatter_db_of(make, ROLE_HZ[1].1, ppm, anti_phase)
}

/// The same for a tone of any role (role A at 500 Hz has the nearest foreign band: K at 830 Hz).
fn worst_splatter_db_of(make: &dyn Fn() -> Placer, hz: f64, ppm: f64, anti_phase: bool) -> f64 {
    let mut worst = -200.0f64;
    for k in 0..8 {
        let t = Tone {
            hz,
            amp: 1036.0,
            phase: f64::from(k) * std::f64::consts::PI / 8.0,
            anti_phase,
        };
        let (l, r, _) = render(make(), t, ppm, 6.0, 480);
        let (own, foreign) = levels(&l, &r, t.hz);
        worst = worst.max(foreign - own);
    }
    worst
}

#[test]
fn hard_placement_cuts_splatter_into_the_bands_of_other_roles() {
    // DIAGNOSE step 2 (L-240): the red-capable reproduction of aud-g4 S-sim-drift-nocorr-250 at the sample level, without capture, encoder or decoder:
    // placement alone (no smoothing) on a fast and on a slow clock; the cut lands at 8 different phases of the tone
    let plain = || Placer::new(RATE, DEFAULT_TOLERANCE_FRAMES);
    let over = worst_splatter_db(&plain, 2500.0, false);
    let gap = worst_splatter_db(&plain, -2500.0, false);
    println!(
        "L240-EVIDENCE plain: overlap worst {over:.1} dB, gap worst {gap:.1} dB (relative to the tone's reference)"
    );
    assert!(
        over > -60.0,
        "the hard overlap cut should be visible above the 60 dB crosstalk threshold: {over:.1} dB"
    );
    assert!(
        gap > -60.0,
        "the hard gap edges should be visible above the 60 dB crosstalk threshold: {gap:.1} dB"
    );
}

#[test]
#[ignore = "diagnostic sweep of the ramp length (L-240, Task 031): run explicitly with --ignored --nocapture"]
fn smoothing_length_sweep() {
    for frames in [0u64, 48, 96, 144, 192, 240, 288, 336, 384, 432, 480, 576] {
        let make = move || Placer::new(RATE, DEFAULT_TOLERANCE_FRAMES).with_smoothing(frames);
        let over = worst_splatter_db(&make, 2500.0, false);
        let over_anti = worst_splatter_db(&make, 2500.0, true);
        let gap = worst_splatter_db(&make, -2500.0, false);
        println!(
            "L240-SWEEP ramp {frames:>3} frames ({:.1} ms): overlap {over:.1} dB, overlap anti-phase {over_anti:.1} dB, gap {gap:.1} dB",
            frames as f64 / 48.0
        );
        let (a_over, a_gap) = (
            worst_splatter_db_of(&make, ROLE_HZ[0].1, 2500.0, false),
            worst_splatter_db_of(&make, ROLE_HZ[0].1, -2500.0, false),
        );
        let (c_over, c_gap) = (
            worst_splatter_db_of(&make, ROLE_HZ[2].1, 2500.0, false),
            worst_splatter_db_of(&make, ROLE_HZ[2].1, -2500.0, false),
        );
        println!(
            "L240-SWEEP          role A: overlap {a_over:.1} dB, gap {a_gap:.1} dB; role C: overlap {c_over:.1} dB, gap {c_gap:.1} dB"
        );
    }
}

/// Worst splatter (dB relative to the reference) of injected events of `step` frames every 0.5 s, over 8 phases.
fn worst_step_db(make: &dyn Fn() -> Placer, hz: f64, step: i64) -> f64 {
    let mut worst = -200.0f64;
    for k in 0..8 {
        let t = Tone {
            hz,
            amp: 1036.0,
            phase: f64::from(k) * std::f64::consts::PI / 8.0,
            anti_phase: false,
        };
        let (l, r, _) = render_with(make(), t, 0.0, step, 50, 6.0, 480);
        let (own, foreign) = levels(&l, &r, t.hz);
        worst = worst.max(foreign - own);
    }
    worst
}

const STEPS: [i64; 12] = [
    97, 150, 240, 480, 1000, 2400, -97, -150, -240, -480, -1000, -2400,
];

#[test]
#[ignore = "diagnostic sweep of the ramp length over event sizes (L-240, Task 031): run explicitly with --ignored --nocapture (release)"]
fn smoothing_length_sweep_over_event_sizes() {
    for frames in [240u64, 336, 384, 480, 576, 720] {
        let make = move || Placer::new(RATE, DEFAULT_TOLERANCE_FRAMES).with_smoothing(frames);
        let mut worst = (-200.0f64, String::new());
        let mut line = String::new();
        for (role, hz) in [("A", ROLE_HZ[0].1), ("B", ROLE_HZ[1].1)] {
            for step in STEPS {
                let w = worst_step_db(&make, hz, step);
                line.push_str(&format!(" {role}{step:+}:{w:.0}"));
                if w > worst.0 {
                    worst = (w, format!("{role} {step:+}"));
                }
            }
        }
        println!(
            "L240-SIZES ramp {frames:>3} ({:.1} ms): worst {:.1} dB at {} |{line}",
            frames as f64 / 48.0,
            worst.0,
            worst.1
        );
    }
}

#[test]
fn smoothed_placement_events_stay_below_the_crosstalk_threshold_in_every_foreign_band() {
    // L-240 acceptance at the sample level (registered before the official generation): with the default ramp, the worst splatter of gaps and
    // overlaps of 97..2400 frames (and of the clock-driven events of a +-2500 ppm source) into the band of any other role is at least 60 dB below the
    // track's own reference - the crosstalk threshold of the finished-file check (`CROSSTALK_DB` of mf-audio-drive). Roles A (500 Hz, nearest foreign
    // band K at 830 Hz) and B (1370 Hz, the role of the simulated source), every size of STEPS (+-480: drop = ramp = packet), 4 phases each (the
    // diagnostic sweeps use 8).
    use recording_core::audio::DEFAULT_SMOOTHING_FRAMES;
    let make =
        || Placer::new(RATE, DEFAULT_TOLERANCE_FRAMES).with_smoothing(DEFAULT_SMOOTHING_FRAMES);
    let mut worst = (-200.0f64, String::new());
    for (role, hz) in [("A", ROLE_HZ[0].1), ("B", ROLE_HZ[1].1)] {
        for step in STEPS {
            for k in 0..4 {
                let t = Tone {
                    hz,
                    amp: 1036.0,
                    phase: f64::from(k) * std::f64::consts::PI / 4.0,
                    anti_phase: k % 2 == 1,
                };
                let (l, r, pl) = render_with(make(), t, 0.0, step, 50, 3.0, 480);
                assert!(pl.counters.accounted());
                assert!(
                    pl.counters.gap_events + pl.counters.overlap_events >= 4,
                    "{role} {step}: the events did not happen"
                );
                let (own, foreign) = levels(&l, &r, hz);
                if foreign - own > worst.0 {
                    worst = (foreign - own, format!("{role} {step:+} phase {k}"));
                }
            }
        }
        for ppm in [2500.0, -2500.0] {
            let w = worst_splatter_db_of(&make, hz, ppm, false);
            if w > worst.0 {
                worst = (w, format!("{role} {ppm} ppm"));
            }
        }
    }
    println!(
        "L240-EVIDENCE smoothed ({DEFAULT_SMOOTHING_FRAMES} frames): worst splatter {:.1} dB at {}",
        worst.0, worst.1
    );
    assert!(
        worst.0 <= -60.0,
        "splatter {:.1} dB at {} (threshold -60 dB)",
        worst.0,
        worst.1
    );
}

#[test]
#[ignore = "diagnostic (L-240, Task 031): the simulated source of the real-path scenarios (jitter 200 us) through the placer alone - run explicitly"]
fn sim_source_events_through_the_placer_alone() {
    use recording_core::audio::DEFAULT_SMOOTHING_FRAMES;
    use recording_core::audio_sim::{SimSource, SimSpec};
    for ppm in [2500.0, -2500.0] {
        for jitter_us in [0u32, 200] {
            for smoothing in [0, DEFAULT_SMOOTHING_FRAMES] {
                let mut src = SimSource::new(
                    SimSpec {
                        ppm,
                        hz: 1370.0,
                        jitter_us,
                        ..Default::default()
                    },
                    0,
                );
                let mut pl = Placer::new(RATE, DEFAULT_TOLERANCE_FRAMES).with_smoothing(smoothing);
                let mut out: Vec<i16> = Vec::new();
                let push = |segs: Vec<Segment>, out: &mut Vec<i16>| {
                    for s in segs {
                        match s {
                            Segment::Data(v) => out.extend_from_slice(&v),
                            Segment::Silence(n) => {
                                out.extend(std::iter::repeat_n(0i16, n as usize * 2))
                            }
                        }
                    }
                };
                while src.next_time_ns() < 30e9 {
                    let (p, at) = src.packet();
                    pl.place(p, at.map(|a| a.round() as i128));
                    let lim = pl.end().saturating_sub(HOLD_FRAMES);
                    push(pl.take_ready(lim), &mut out);
                }
                let end = pl.end();
                push(pl.finish(end), &mut out);
                let l: Vec<f32> = out
                    .iter()
                    .step_by(2)
                    .map(|v| f32::from(*v) / 32768.0)
                    .collect();
                let r: Vec<f32> = out
                    .iter()
                    .skip(1)
                    .step_by(2)
                    .map(|v| f32::from(*v) / 32768.0)
                    .collect();
                let (own, foreign) = levels(&l, &r, 1370.0);
                println!(
                    "L240-SIMPATH ppm {ppm:+} jitter {jitter_us} us smoothing {smoothing}: events {}, own {own:.1} dBFS, worst foreign {:.1} dB below",
                    pl.counters.gap_events + pl.counters.overlap_events,
                    own - foreign
                );
            }
        }
    }
}

/// The placer's track of the simulated source (as in [`sim_source_events_through_the_placer_alone`]), interleaved i16.
fn sim_track(ppm: f64, smoothing: u64, seconds: f64) -> Vec<i16> {
    use recording_core::audio_sim::{SimSource, SimSpec};
    let mut src = SimSource::new(
        SimSpec {
            ppm,
            hz: 1370.0,
            jitter_us: 200,
            ..Default::default()
        },
        0,
    );
    let mut pl = Placer::new(RATE, DEFAULT_TOLERANCE_FRAMES).with_smoothing(smoothing);
    let mut out: Vec<i16> = Vec::new();
    let push = |segs: Vec<Segment>, out: &mut Vec<i16>| {
        for s in segs {
            match s {
                Segment::Data(v) => out.extend_from_slice(&v),
                Segment::Silence(n) => out.extend(std::iter::repeat_n(0i16, n as usize * 2)),
            }
        }
    };
    while src.next_time_ns() < seconds * 1e9 {
        let (p, at) = src.packet();
        pl.place(p, at.map(|a| a.round() as i128));
        let lim = pl.end().saturating_sub(HOLD_FRAMES);
        push(pl.take_ready(lim), &mut out);
    }
    let end = pl.end();
    push(pl.finish(end), &mut out);
    out
}

#[test]
#[ignore = "diagnostic (L-240, Task 031): the placer's track through the recorder's audio codec (AAC 128k, pinned FFmpeg in MF_DIAG_FFMPEG) - run explicitly"]
fn sim_source_events_through_the_codec() {
    use recording_core::audio::DEFAULT_SMOOTHING_FRAMES;
    let Ok(ffmpeg) = std::env::var("MF_DIAG_FFMPEG") else {
        println!("L240-CODEC NOT RUN: MF_DIAG_FFMPEG not set");
        return;
    };
    let dir = std::path::PathBuf::from(std::env::var("MF_DIAG_DIR").expect("MF_DIAG_DIR"));
    let codec = |pcm: &[i16], name: &str| -> (Vec<f32>, Vec<f32>) {
        let raw = dir.join(format!("{name}.s16"));
        let m4a = dir.join(format!("{name}.m4a"));
        std::fs::write(
            &raw,
            pcm.iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<u8>>(),
        )
        .expect("write");
        let st = std::process::Command::new(&ffmpeg)
            .args([
                "-hide_banner",
                "-v",
                "error",
                "-y",
                "-f",
                "s16le",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-i",
            ])
            .arg(&raw)
            .args(["-c:a", "aac", "-b:a", "128k"])
            .arg(&m4a)
            .status()
            .expect("ffmpeg");
        assert!(st.success());
        let out = std::process::Command::new(&ffmpeg)
            .args(["-hide_banner", "-v", "error", "-i"])
            .arg(&m4a)
            .args(["-ac", "2", "-ar", "48000", "-f", "f32le", "-"])
            .output()
            .expect("ffmpeg");
        let v: Vec<f32> = out
            .stdout
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        (
            v.iter().step_by(2).copied().collect(),
            v.iter().skip(1).step_by(2).copied().collect(),
        )
    };
    for ppm in [2500.0, -2500.0] {
        for smoothing in [0, DEFAULT_SMOOTHING_FRAMES, 720, 960] {
            let pcm = sim_track(ppm, smoothing, 30.0);
            let l: Vec<f32> = pcm
                .iter()
                .step_by(2)
                .map(|v| f32::from(*v) / 32768.0)
                .collect();
            let r: Vec<f32> = pcm
                .iter()
                .skip(1)
                .step_by(2)
                .map(|v| f32::from(*v) / 32768.0)
                .collect();
            let (own0, f0) = levels(&l, &r, 1370.0);
            let (dl, dr) = codec(&pcm, &format!("sim{ppm:+}-s{smoothing}"));
            // without the first and the last 0.5 s (the encoder's priming and flush)
            let cut = |v: &[f32]| v[24_000..v.len() - 24_000].to_vec();
            let (own1, f1) = levels(&cut(&dl), &cut(&dr), 1370.0);
            println!(
                "L240-CODEC ppm {ppm:+} smoothing {smoothing}: before the codec {:.1} dB below, after AAC 128k {:.1} dB below (own {own0:.1} / {own1:.1} dBFS)",
                own0 - f0,
                own1 - f1
            );
        }
        // the same tone without any event, through the codec: the codec's own floor in the foreign bands
        let clean: Vec<i16> = (0..30 * 48_000u64)
            .flat_map(|s| {
                let v = (1036.0 * (2.0 * std::f64::consts::PI * 1370.0 * s as f64 / 48_000.0).sin())
                    .round() as i16;
                [v, v]
            })
            .collect();
        let (dl, dr) = codec(&clean, "clean");
        let (own, f) = levels(
            &dl[24_000..dl.len() - 24_000],
            &dr[24_000..dr.len() - 24_000],
            1370.0,
        );
        println!("L240-CODEC no event (codec floor): {:.1} dB below", own - f);
    }
}
