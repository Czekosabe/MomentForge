//! Scan and stream-copy remux against the real FFmpeg build (ignored by default: needs `tools/ffmpeg-lgpl` and the synthetic media of
//! `scripts/make-task012-media.ps1`). Output goes to a folder this test creates under the system temp directory and removes afterwards.

use std::path::{Path, PathBuf};

use edit_core::time::Time;
use player_ffmpeg::mux::{CANCELLED, RemuxJob, SegmentSpec, StreamCopy, StreamKind};
use player_ffmpeg::{Ffmpeg, FfmpegOptions, HwMode, find_local_ffmpeg};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn ff() -> Ffmpeg {
    let dir = find_local_ffmpeg(&repo()).expect("local FFmpeg LGPL build (tools/ffmpeg-lgpl)");
    Ffmpeg::load(&FfmpegOptions {
        dir,
        hw: HwMode::Software,
    })
    .expect("FFmpeg loads")
}

fn source() -> String {
    repo()
        .join("perf-results/task012/media-seek/sk_cfr30_gop30.mp4")
        .to_string_lossy()
        .into_owned()
}

struct Tmp(PathBuf);
impl Tmp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("mf-scanremux-{}", std::process::id()));
        std::fs::create_dir_all(&p).expect("temp folder");
        Tmp(p)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        if self.0.starts_with(std::env::temp_dir())
            && self
                .0
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("mf-scanremux-"))
        {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
#[ignore = "needs the local LGPL FFmpeg build and the synthetic media"]
fn scan_reads_every_packet_and_remux_reproduces_timestamps_exactly() {
    let f = ff();
    let src = source();
    let never = || false;
    let scan = f.scan(&src, &never, 1_000_000).unwrap();
    let v = scan
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Video)
        .unwrap();
    let a = scan
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Audio)
        .unwrap();
    assert!(
        v.packets.len() > 100
            && v.packets[0].key
            && v.packets.iter().all(|p| p.pts.is_some() && p.dts.is_some())
    );
    assert!(scan.container.contains("mp4"), "{}", scan.container);
    // the first GOP: video packets [0, k2) where k2 is the second key frame; audio packets starting before that time
    let k2 = v
        .packets
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, p)| p.key)
        .map(|(i, _)| i)
        .unwrap();
    let end_t = Time::from_ticks(
        v.packets[k2].pts.unwrap(),
        edit_core::time::TimeBase::new(v.time_base.0 as u32, v.time_base.1 as u32).unwrap(),
    );
    let atb = edit_core::time::TimeBase::new(a.time_base.0 as u32, a.time_base.1 as u32).unwrap();
    let a_end = a
        .packets
        .iter()
        .position(|p| Time::from_ticks(p.pts.unwrap(), atb) >= end_t)
        .unwrap();
    let job = RemuxJob {
        input: src.clone(),
        output: String::new(),
        format: "mp4".into(),
        streams: vec![v.index, a.index],
        segments: vec![SegmentSpec {
            shift: Time::ZERO,
            copies: vec![
                StreamCopy {
                    src_stream: v.index,
                    first: 0,
                    end: k2,
                    expect_first_pts: v.packets[0].pts,
                },
                StreamCopy {
                    src_stream: a.index,
                    first: 0,
                    end: a_end,
                    expect_first_pts: a.packets[0].pts,
                },
            ],
        }],
    };
    let tmp = Tmp::new();
    let out = tmp.0.join("out.part");
    std::fs::write(&out, b"").unwrap();
    let job = RemuxJob {
        output: out.to_string_lossy().into_owned(),
        ..job
    };
    let mut last = 0.0;
    let rep = f.remux(&job, &never, &mut |p| last = p).unwrap();
    assert_eq!(rep.packets, vec![k2, a_end]);
    assert_eq!(
        rep.inexact_timestamps, 0,
        "mp4 -> mp4 keeps the time base: no rounding"
    );
    assert!((last - 1.0).abs() < 1e-6);
    // the output is its own, readable file: same packets, same timestamps
    let o = f.scan(&out.to_string_lossy(), &never, 1_000_000).unwrap();
    let ov = o
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Video)
        .unwrap();
    let oa = o
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Audio)
        .unwrap();
    assert_eq!(ov.packets.len(), k2);
    assert_eq!(oa.packets.len(), a_end);
    assert!(ov.packets[0].key);
    let (sp, op): (Vec<_>, Vec<_>) = (
        v.packets[..k2].iter().map(|p| p.pts).collect(),
        ov.packets.iter().map(|p| p.pts).collect(),
    );
    assert_eq!(rep.out_time_bases[0], v.time_base);
    assert_eq!(sp, op, "presentation timestamps are reproduced exactly");
    // the source was only read
    assert_eq!(
        std::fs::metadata(&src).unwrap().len(),
        std::fs::metadata(repo().join("perf-results/task012/media-seek/sk_cfr30_faststart.mp4"))
            .unwrap()
            .len()
    );
}

#[test]
#[ignore = "needs the local LGPL FFmpeg build and the synthetic media"]
fn cancel_and_a_changed_file_stop_the_remux_with_an_error() {
    let f = ff();
    let src = source();
    let scan = f.scan(&src, &|| false, 1_000_000).unwrap();
    let v = scan
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Video)
        .unwrap();
    let tmp = Tmp::new();
    let out = tmp.0.join("o.part");
    std::fs::write(&out, b"").unwrap();
    let mk = |expect: Option<i64>| RemuxJob {
        input: src.clone(),
        output: out.to_string_lossy().into_owned(),
        format: "mp4".into(),
        streams: vec![v.index],
        segments: vec![SegmentSpec {
            shift: Time::ZERO,
            copies: vec![StreamCopy {
                src_stream: v.index,
                first: 0,
                end: 30,
                expect_first_pts: expect,
            }],
        }],
    };
    let e = f
        .remux(&mk(v.packets[0].pts), &|| true, &mut |_| {})
        .unwrap_err();
    assert_eq!(e, CANCELLED);
    let e = f
        .remux(&mk(Some(123_456_789)), &|| false, &mut |_| {})
        .unwrap_err();
    assert!(e.contains("the scan said"), "{e}");
    // a scan that is cancelled / over the packet limit
    assert_eq!(f.scan(&src, &|| true, 10).unwrap_err(), CANCELLED);
    assert!(
        f.scan(&src, &|| false, 10)
            .unwrap_err()
            .contains("too large")
    );
    // an unsupported output container is refused up front
    let mut bad = mk(None);
    bad.format = "avi".into();
    assert!(
        f.remux(&bad, &|| false, &mut |_| {})
            .unwrap_err()
            .contains("unsupported output container")
    );
}

#[test]
#[ignore = "needs the local LGPL FFmpeg build and the Task 013 synthetic corpus (scripts/make-task013-media.ps1)"]
fn probe_reports_explicit_audio_start_offsets_0_500_1500_ms() {
    let f = ff();
    let file = repo().join("perf-results/task013/media/film5min.mp4");
    let p = f.probe(&file.to_string_lossy()).unwrap();
    let starts: Vec<Option<i64>> = p.audio.iter().map(|a| a.start).collect();
    // 100 ns units; the first packet of an AAC track may start slightly before its nominal offset (encoder priming), never after the next packet
    let near = |v: Option<i64>, ms: i64| v.is_some_and(|x| (x - ms * 10_000).abs() <= 25 * 10_000);
    assert!(
        near(starts[0], 0) && near(starts[1], 500) && near(starts[2], 1500),
        "{starts:?}"
    );
    assert_eq!(starts.len(), 3);
    // a track is never given an invented 0: a file without audio packets in the scanned window reports None (covered by the unit tests of the editor)
}
