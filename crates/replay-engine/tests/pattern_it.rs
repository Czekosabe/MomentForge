//! Task 052/054: the frame pattern (v2) carries ABSOLUTE numbers. Short real encode/decode of the ranges that broke v1 (around 65 536), the end of an 8 h
//! session (1 728 000 pictures at 60 FPS), and the last numbers the pattern can carry. The generator ends at the limit instead of repeating numbers.
mod common;

use replay_engine::synth::{NUMBER_LIMIT, PATTERN_VERSION, PatternVersion, SynthProvider};
use replay_engine::types::{MediaProvider, SlotResult};
use replay_engine::verify::{
    ExpectedFrames, check_range, check_sequence, read_frames, read_picture_bgra,
};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Pictures straight from the generator, no encoder: the detector reads exactly what was drawn, at both sizes the application uses.
#[test]
fn the_generator_draws_absolute_numbers_that_the_detector_reads_back() {
    for (w, h) in [(640usize, 360usize), (1920, 1080)] {
        let (mut p, _c) = SynthProvider::new(w, h, 60, 3, None, Duration::ZERO, 5);
        let p = &mut p;
        for n in [
            0u64,
            1,
            65_535,
            65_536,
            65_537,
            131_072,
            1_727_999,
            1_728_000,
            NUMBER_LIMIT - 1,
        ] {
            let pic = p.picture_bgra(n, 0);
            let r = read_picture_bgra(&pic, w, PatternVersion::V2);
            assert_eq!(r.index, Some(n as u32), "{w}x{h} n={n}");
            assert_eq!(r.session, Some(6), "default session of token 5");
        }
    }
    assert_eq!(PATTERN_VERSION, "mf-replay-pattern/2");
}

#[test]
fn the_generator_ends_at_the_pattern_limit_and_never_repeats_a_number() {
    let (mut p, c) = SynthProvider::new(640, 360, 60, 1, None, Duration::ZERO, 1);
    p = p.with_first_slot(NUMBER_LIMIT - 3).with_session(9);
    let mut seen = Vec::new();
    loop {
        match p.next_slot() {
            SlotResult::Slot(s) => seen.push(read_picture_bgra(&s.video, 640, PatternVersion::V2)),
            SlotResult::Finished => break,
            other => panic!("unexpected {other:?}"),
        }
        assert!(seen.len() <= 3);
    }
    assert_eq!(
        seen.iter()
            .map(|f| f.index.expect("unexpected failure in a test or example"))
            .collect::<Vec<_>>(),
        [
            NUMBER_LIMIT as u32 - 3,
            NUMBER_LIMIT as u32 - 2,
            NUMBER_LIMIT as u32 - 1
        ]
    );
    assert!(seen.iter().all(|f| f.session == Some(9)));
    assert_eq!(c.next_slot(), NUMBER_LIMIT);
}

fn encode(
    work: &std::path::Path,
    name: &str,
    w: usize,
    h: usize,
    numbers: std::ops::Range<u64>,
) -> std::path::PathBuf {
    let cfg = common::config(&work.join("b"), &work.join("l"), &work.join("calls.log"));
    let out = work.join(format!("{name}.mp4"));
    let mut child = Command::new(&cfg.ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "-s",
            &format!("{w}x{h}"),
            "-r",
            "60",
            "-i",
            "-",
        ])
        .args([
            "-c:v",
            "h264_nvenc",
            "-b:v",
            "20M",
            "-g",
            "30",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&out)
        .stdin(Stdio::piped())
        .spawn()
        .expect("encoder");
    let (mut p, _c) = SynthProvider::new(w, h, 60, 1, None, Duration::ZERO, 2);
    let mut stdin = child.stdin.take().expect("stdin");
    for n in numbers {
        stdin.write_all(&p.picture_bgra(n, 0)).expect("write");
    }
    drop(stdin);
    assert!(child.wait().expect("wait").success());
    out
}

#[test]
#[ignore = "real NVENC encode + decode (about 10 launches); run through scripts/test-replay-engine.ps1"]
fn the_ranges_that_broke_v1_survive_a_real_encode_and_decode_with_their_absolute_numbers() {
    let work = common::work_dir("pattern");
    let cfg = common::config(&work.join("b"), &work.join("l"), &work.join("calls.log"));
    let ranges: [(&str, u64, u64); 3] = [
        ("around-65536", 65_534, 65_539),
        ("end-of-8h", 1_727_998, 1_728_003),
        ("pattern-limit", NUMBER_LIMIT - 5, NUMBER_LIMIT),
    ];
    for (w, h) in [(1920usize, 1080usize), (640, 360)] {
        for (name, a, b) in ranges {
            let clip = encode(&work, &format!("{name}-{w}"), w, h, a..b);
            let frames =
                read_frames(&cfg.ffmpeg, &clip, Some(&work.join("calls.log"))).expect("decode");
            let session = frames[0].session.expect("session readable");
            let c = check_range(
                &frames,
                ExpectedFrames {
                    session,
                    first: a as u32,
                    count: (b - a) as u32,
                },
            );
            assert!(c.exact, "{name} {w}x{h}: {c:?}");
            let s = check_sequence(&frames);
            assert_eq!(
                (s.gaps, s.repeats, s.out_of_order, s.unreadable),
                (0, 0, 0, 0),
                "{name} {w}x{h}"
            );
            // the same clip against the range shifted by exactly 65 536: must NOT be accepted
            if a >= 65_536 {
                let wrong = check_range(
                    &frames,
                    ExpectedFrames {
                        session,
                        first: (a - 65_536) as u32,
                        count: (b - a) as u32,
                    },
                );
                assert!(
                    !wrong.exact && wrong.newer == (b - a) as usize,
                    "{name}: {wrong:?}"
                );
            }
        }
    }
}

/// The numbering of the REAL test window (`mf-capwin`) is the 32-bit pattern of `recording_core::synthetic`: absolute numbers must read back unchanged across the
/// old 16-bit wrap, the end of an 8 h session and 2^24, and two numbers that agree modulo 65 536 must read differently.
#[test]
fn the_real_test_window_numbering_is_absolute_across_the_old_wrap() {
    use recording_core::synthetic::{fill_bgra, read_index};
    let (w, h) = (1280usize, 720usize);
    let mut buf = vec![0u8; w * h * 4];
    let mut last = None;
    for n in [
        0u32,
        65_534,
        65_535,
        65_536,
        65_537,
        65_538,
        131_072,
        1_727_999,
        1_728_000,
        16_777_215,
        16_777_216,
        16_777_217,
        u32::MAX - 1,
        u32::MAX,
    ] {
        fill_bgra(&mut buf, w, h, n);
        let got = read_index(|x, y| buf[(y * w + x) * 4]);
        assert_eq!(got, Some(n), "mf-capwin numbering of {n}");
        assert_ne!(last, got);
        last = got;
    }
}
