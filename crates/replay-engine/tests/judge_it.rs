//! Task 054: the judge of finished clips and the authorisation of a full trial, tested without FFmpeg.
//!
//! The "clip" of these tests is cut straight from the generator's own slots (pictures read back from the BGRA picture by the real detector, audio from the
//! slot bytes), so the baseline is a clip that is correct by construction; every mutation of it must then be caught by the judge. The authorisation tests run on
//! MOCK decision texts only: nothing here can start a full trial and no owner decision is written.
mod common;

use common::judge::{
    Authorisation, Claim, Evidence, Observation, authorise_full, judge, parse_date_days, plan_hash,
};
use replay_engine::synth::{PatternVersion, SynthProvider};
use replay_engine::types::{MediaProvider, SlotResult};
use replay_engine::verify::{FrameRead, read_picture_bgra};
use std::time::Duration;

const SESSION: u8 = 7;
const FPS: u32 = 60;

struct Slots {
    frames: Vec<FrameRead>,
    pcm: Vec<Vec<i16>>,
}

/// 4 s of the generator: 240 numbered pictures and 3 audio tracks of 192 000 samples.
fn four_seconds() -> Slots {
    let (prov, _c) = SynthProvider::new(640, 360, FPS, 3, Some(240), Duration::ZERO, 5);
    let mut prov = prov.with_session(SESSION);
    let (mut frames, mut pcm) = (Vec::new(), vec![Vec::new(); 3]);
    loop {
        match prov.next_slot() {
            SlotResult::Slot(s) => {
                frames.push(read_picture_bgra(&s.video, 640, PatternVersion::V2));
                for (t, a) in s.audio.iter().enumerate() {
                    pcm[t].extend(
                        a.as_chunks::<4>()
                            .0
                            .iter()
                            .map(|c| i16::from_le_bytes([c[0], c[1]])),
                    );
                }
            }
            SlotResult::Finished => break,
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(frames.len(), 240);
    assert!(pcm.iter().all(|p| p.len() == 192_000));
    Slots { frames, pcm }
}

fn claim(t_us: u64, requested_us: u64) -> Claim {
    Claim {
        id: 1,
        session: SESSION,
        t_us,
        requested_us,
        history_start_us: 0,
        fps: FPS,
        tracks: 3,
    }
}

/// The clip the exporter should have produced for `claim`: pictures and audio cut from the generator's slots.
fn ideal(s: &Slots, c: &Claim) -> (Vec<FrameRead>, Vec<Vec<i16>>) {
    let e = c.expectation();
    let (a, b) = (e.first as usize, (e.first + e.count) as usize);
    let pcm = s
        .pcm
        .iter()
        .map(|p| p[e.first_sample as usize..e.end_sample as usize].to_vec())
        .collect();
    (s.frames[a..b].to_vec(), pcm)
}

fn verdict(c: &Claim, frames: &[FrameRead], pcm: &[Vec<i16>], t: u64, x: u64) -> Evidence {
    judge(
        c,
        &Observation {
            frames,
            pcm,
            delay: 0,
            report_t_us: t,
            report_x_us: x,
        },
    )
}

#[test]
fn the_expectation_uses_integer_ceil_and_a_300_s_history_is_exactly_18000_frames() {
    let c = Claim {
        history_start_us: 0,
        ..claim(306_012_345, 300_000_000)
    };
    let e = c.expectation();
    assert_eq!(e.count, 18_000, "300 s at 60 fps");
    assert_eq!(e.x_us, 300_000_000);
    // ceil((T-X)*fps) = ceil(6_012_345 * 60 / 1e6) = ceil(360.7407) = 361
    assert_eq!(e.first, 361);
    assert_eq!(e.first + e.count, 18_361);
    // the last picture of the clip starts before T, the next one does not
    assert!(e.first + e.count - 1 < 306_012_345 * 60 / 1_000_000 + 1);
    // exactly on a picture: T = 5 s, X = 1 s -> pictures 240..=299 (the picture at T is NOT in)
    let e = claim(5_000_000, 1_000_000).expectation();
    assert_eq!((e.first, e.count), (240, 60));
    // a shorter history than requested
    let c = Claim {
        history_start_us: 4_500_000,
        ..claim(5_000_000, 1_000_000)
    };
    let e = c.expectation();
    assert_eq!(e.x_us, 500_000);
    assert_eq!((e.first, e.count), (270, 30));
    // the end of an 8 h run stays far under the numbering limit
    let end = 8 * 3600 * 1_000_000u64;
    let e = claim(end, 300_000_000).expectation();
    assert_eq!(e.first + e.count, 8 * 3600 * 60);
    assert!(e.first + e.count < replay_engine::synth::NUMBER_LIMIT);
}

#[test]
fn a_correct_clip_passes_and_every_mutation_is_caught() {
    let s = four_seconds();
    let c = claim(3_900_000, 3_000_000);
    let e = c.expectation();
    let (frames, pcm) = ideal(&s, &c);
    assert_eq!(e.count, 180);
    assert_eq!(
        verdict(&c, &frames, &pcm, e.t_us, e.x_us),
        Evidence::Pass,
        "the baseline"
    );

    let fails = |name: &str, f: &[FrameRead], p: &[Vec<i16>], t: u64, x: u64| {
        let v = verdict(&c, f, p, t, x);
        assert!(matches!(v, Evidence::Fail(_)), "{name}: {v:?}");
    };

    // a skipped picture
    let mut m = frames.clone();
    m.remove(90);
    fails("skip one frame", &m, &pcm, e.t_us, e.x_us);
    // the middle of the clip dropped
    let mut m = frames.clone();
    m.drain(80..120);
    fails("dropped middle", &m, &pcm, e.t_us, e.x_us);
    // a repeated picture
    let mut m = frames.clone();
    m[50] = m[49];
    fails("repeat", &m, &pcm, e.t_us, e.x_us);
    // two pictures swapped
    let mut m = frames.clone();
    m.swap(30, 31);
    fails("swap", &m, &pcm, e.t_us, e.x_us);
    // half of the clip from another session
    let mut m = frames.clone();
    for f in &mut m[90..] {
        f.session = Some(SESSION + 1);
    }
    fails("swapped sessions", &m, &pcm, e.t_us, e.x_us);
    // a file shifted by one picture TOGETHER with its report: pictures, audio and the reported T all moved by 1/60 s
    let shifted = Claim {
        t_us: 3_900_000 + 16_667,
        ..c.clone()
    };
    let (sf, sp) = ideal(&s, &shifted);
    let se = shifted.expectation();
    assert_eq!(
        verdict(&shifted, &sf, &sp, se.t_us, se.x_us),
        Evidence::Pass,
        "that clip is right for ITS command"
    );
    fails(
        "file and report shifted together",
        &sf,
        &sp,
        se.t_us,
        se.x_us,
    );
    // only the report shifted
    fails("T shifted in the report", &frames, &pcm, e.t_us + 1, e.x_us);
    // a lost track, a silent track, tracks in the wrong order, a track cut short, audio shifted by one picture
    fails("lost track", &frames, &pcm[..2], e.t_us, e.x_us);
    let mut p = pcm.clone();
    p[1] = vec![0; p[1].len()];
    fails("silent track", &frames, &p, e.t_us, e.x_us);
    let mut p = pcm.clone();
    p.swap(0, 1);
    fails("wrong track order", &frames, &p, e.t_us, e.x_us);
    let mut p = pcm.clone();
    let cut = p[2].len() - 2_000;
    p[2].truncate(cut);
    fails("track ends before T", &frames, &p, e.t_us, e.x_us);
    let mut p = pcm.clone();
    p[0].drain(..800);
    p[0].extend(vec![0; 800]);
    fails("audio shifted by a picture", &frames, &p, e.t_us, e.x_us);
    let mut p = pcm.clone();
    let extra = s.pcm[0][e.end_sample as usize..e.end_sample as usize + 4_000].to_vec();
    p[0].extend(extra);
    fails("source audio after T", &frames, &p, e.t_us, e.x_us);
}

#[test]
fn a_detector_that_reads_nothing_is_no_evidence_and_never_a_pass() {
    let s = four_seconds();
    let c = claim(3_900_000, 3_000_000);
    let e = c.expectation();
    let (frames, pcm) = ideal(&s, &c);
    let blind: Vec<FrameRead> = frames
        .iter()
        .map(|_| FrameRead {
            index: None,
            session: None,
            marker: None,
        })
        .collect();
    assert!(matches!(
        verdict(&c, &blind, &pcm, e.t_us, e.x_us),
        Evidence::Unproven(_)
    ));
    assert!(matches!(
        verdict(&c, &[], &pcm, e.t_us, e.x_us),
        Evidence::Unproven(_)
    ));
    // a non-silent track in which the burst detector finds nothing (a constant level)
    let mut p = pcm.clone();
    p[1] = vec![1_000; p[1].len()];
    let v = verdict(&c, &frames, &p, e.t_us, e.x_us);
    assert!(matches!(v, Evidence::Unproven(_)), "{v:?}");
    assert!(!v.is_pass());
}

const PLAN: &str = "# plan 8 h\r\nstep one\r\nstep two\r\n";

fn mock_row(id: &str, plan: &str, scope: &str, until: &str) -> String {
    format!(
        "| D-001 | something |\n| {id} | **Zgoda na próbę 8 h.** [AUTORYZACJA-8H plan={plan} zakres={scope} wazna-do={until}] |\n| D-999 | later |\n"
    )
}

fn auth<'a>(id: &'a str, text: &'a str, committed: bool, today: &str) -> Result<(), String> {
    authorise_full(&Authorisation {
        decision_id: id,
        decisions_text: text,
        decisions_committed: committed,
        plan_text: PLAN,
        today_days: parse_date_days(today).expect("date"),
    })
}

#[test]
fn a_full_trial_needs_a_real_matching_unexpired_committed_decision() {
    let good = mock_row(
        "D-777",
        &plan_hash(PLAN),
        "synthetic-own-processes",
        "2027-01-31",
    );
    assert_eq!(
        auth("D-777", &good, true, "2026-12-21"),
        Ok(()),
        "the mock authorisation itself is accepted"
    );
    assert_eq!(
        auth("D-777", &good, true, "2027-01-31"),
        Ok(()),
        "the last valid day"
    );
    // the line ends of the plan do not change its identity
    assert_eq!(plan_hash("a\r\nb\r\n"), plan_hash("a\nb\n"));

    let refused = |name: &str, r: Result<(), String>| {
        assert!(r.is_err(), "{name}: must be refused, got {r:?}");
        println!("REFUSED {name}: {}", r.unwrap_err());
    };
    refused("absent id", auth("", &good, true, "2026-12-21"));
    refused("blank id", auth("   ", &good, true, "2026-12-21"));
    refused("not an id", auth("because", &good, true, "2026-12-21"));
    refused("fictitious id", auth("D-778", &good, true, "2026-12-21"));
    refused(
        "id of a decision without the marker",
        auth("D-001", &good, true, "2026-12-21"),
    );
    refused(
        "uncommitted record",
        auth("D-777", &good, false, "2026-12-21"),
    );
    refused("expired", auth("D-777", &good, true, "2027-02-01"));
    let other_plan = mock_row(
        "D-777",
        &plan_hash("another plan"),
        "synthetic-own-processes",
        "2027-01-31",
    );
    refused(
        "another plan",
        auth("D-777", &other_plan, true, "2026-12-21"),
    );
    let other_scope = mock_row("D-777", &plan_hash(PLAN), "real-games", "2027-01-31");
    refused(
        "another scope",
        auth("D-777", &other_scope, true, "2026-12-21"),
    );
    let bad_date = mock_row(
        "D-777",
        &plan_hash(PLAN),
        "synthetic-own-processes",
        "2027-02-30",
    );
    refused(
        "impossible date",
        auth("D-777", &bad_date, true, "2026-12-21"),
    );
    let unknown = good.replace("wazna-do=", "extra=1 wazna-do=");
    refused("unknown field", auth("D-777", &unknown, true, "2026-12-21"));
    let unclosed = good.replace(']', "");
    refused(
        "unclosed marker",
        auth("D-777", &unclosed, true, "2026-12-21"),
    );
    // a marker quoted in another decision's row does not authorise the id asked for
    refused(
        "marker of another row",
        auth("D-999", &good, true, "2026-12-21"),
    );
}

#[test]
fn dates_are_real_calendar_dates() {
    assert_eq!(parse_date_days("1970-01-01"), Some(0));
    assert!(parse_date_days("2024-02-29").is_some());
    assert_eq!(parse_date_days("2025-02-29"), None);
    assert_eq!(parse_date_days("2026-13-01"), None);
    assert_eq!(parse_date_days("26-12-21"), None);
    assert_eq!(parse_date_days("2026-12-21-1"), None);
    assert_eq!(
        parse_date_days("2026-12-22").expect("a") - parse_date_days("2026-12-21").expect("b"),
        1
    );
}

#[test]
fn the_real_repository_holds_no_authorisation_for_the_full_trial() {
    // The agent never writes an owner decision: against the REAL docs/DECISIONS.md a fictitious id is refused.
    let root = common::repo_root();
    let decisions =
        std::fs::read_to_string(root.join("docs").join("DECISIONS.md")).expect("DECISIONS.md");
    let plan = std::fs::read_to_string(
        root.join("docs")
            .join("procedures")
            .join("INSTANT_REPLAY_STABILITY_8H.md"),
    )
    .expect("plan");
    let r = authorise_full(&Authorisation {
        decision_id: "D-999999",
        decisions_text: &decisions,
        decisions_committed: true,
        plan_text: &plan,
        today_days: common::judge::today_days(),
    });
    assert!(r.is_err(), "{r:?}");
}

#[test]
fn an_audio_end_within_one_aac_frame_of_t_passes_and_more_than_a_frame_is_a_cut_track() {
    let s = four_seconds();
    let c = claim(3_900_000, 3_000_000);
    let e = c.expectation();
    let (frames, pcm) = ideal(&s, &c);
    // the measured case: every track 27 samples short of T (Task 054 smoke trial)
    let mut p = pcm.clone();
    for t in &mut p {
        let n = t.len() - 27;
        t.truncate(n);
    }
    assert_eq!(
        verdict(&c, &frames, &p, e.t_us, e.x_us),
        Evidence::Pass,
        "within the AAC granularity"
    );
    // more than one AAC frame short is a cut track
    let mut p = pcm.clone();
    let n = p[1].len() - 1_100;
    p[1].truncate(n);
    assert!(matches!(
        verdict(&c, &frames, &p, e.t_us, e.x_us),
        Evidence::Fail(_)
    ));
}
