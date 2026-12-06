//! Cross-check of the hand-written FFI layouts against an INDEPENDENT reader: the `ffprobe` of the same local LGPL build.
//!
//! The struct offsets in `ffi.rs` come from the real headers; this test proves they still read the right fields (a wrong offset would return
//! garbage sizes/rates/ids). Tests that need the local FFmpeg build and the synthetic HEVC media are `#[ignore]`d with a reason and are run
//! explicitly by the quality procedure (`cargo test -p player-ffmpeg -- --ignored`); "ignored" is reported as NOT RUN, never as PASS.
//! The negative tests need nothing external and always run.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use player_ffmpeg::{Ffmpeg, FfmpegOptions, HwMode, find_local_ffmpeg};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn media(name: &str) -> PathBuf {
    repo().join("perf-results/task012/media-hevc").join(name)
}

fn ffprobe_flat(dir: &Path, file: &Path) -> BTreeMap<String, String> {
    let exe = dir.join("ffprobe.exe");
    let out = Command::new(&exe)
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "flat",
        ])
        .arg(file)
        .output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", exe.display()));
    assert!(out.status.success(), "ffprobe failed on {}", file.display());
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.trim_matches('"').to_string()))
        .collect()
}

fn local_dir() -> PathBuf {
    find_local_ffmpeg(&repo()).expect(
        "local FFmpeg LGPL build not found under tools/ffmpeg-lgpl (see docs/DEPENDENCIES.md)",
    )
}

#[test]
fn wrong_directory_is_an_explicit_error() {
    let e = Ffmpeg::load(&FfmpegOptions {
        dir: std::env::temp_dir().join("mf-no-such-ffmpeg-dir"),
        hw: HwMode::Required,
    })
    .unwrap_err();
    assert!(
        e.contains("FFmpeg folder") && e.contains("mf-no-such-ffmpeg-dir"),
        "{e}"
    );
}

#[test]
fn relative_and_non_directory_paths_are_refused_before_anything_is_loaded() {
    let load = |dir: PathBuf| {
        Ffmpeg::load(&FfmpegOptions {
            dir,
            hw: HwMode::Software,
        })
        .unwrap_err()
    };
    let e = load(PathBuf::from("tools/ffmpeg-lgpl"));
    assert!(e.contains("must be an absolute path"), "{e}");
    let e = load(PathBuf::from("."));
    assert!(e.contains("must be an absolute path"), "{e}");
    let e = load(repo().join("Cargo.toml"));
    assert!(
        e.contains("not a folder") || e.contains("FFmpeg folder"),
        "{e}"
    );
}

#[test]
fn directory_without_the_libraries_is_refused_each_time() {
    // a failed load must not be cached as a success
    for _ in 0..2 {
        let e = Ffmpeg::load(&FfmpegOptions {
            dir: repo().join("docs"),
            hw: HwMode::Software,
        })
        .unwrap_err();
        assert!(e.contains("avutil-60.dll"), "{e}");
    }
}

#[test]
fn a_dll_that_is_not_the_pinned_build_is_refused_by_hash() {
    // a folder whose files have the right names but other content: refused BEFORE LoadLibrary runs any code
    let d = std::env::temp_dir().join(format!("mf-ffpin-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    for (name, _) in player_ffmpeg::ffi::PINNED_DLLS {
        std::fs::write(d.join(name), b"not a dll").unwrap();
    }
    let e = Ffmpeg::load(&FfmpegOptions {
        dir: d.clone(),
        hw: HwMode::Software,
    })
    .unwrap_err();
    assert!(
        e.contains("not the verified build") && e.contains("avutil-60.dll"),
        "{e}"
    );
    // only the folder created above is removed
    assert!(
        d.starts_with(std::env::temp_dir())
            && d.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("mf-ffpin-")
    );
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
#[ignore = "needs the local LGPL FFmpeg build (tools/ffmpeg-lgpl) and the synthetic media from scripts/make-task012-hevc-media.ps1"]
fn probe_matches_ffprobe() {
    let dir = local_dir();
    let ff = Ffmpeg::load(&FfmpegOptions {
        dir: dir.clone(),
        hw: HwMode::Software,
    })
    .unwrap();
    for name in [
        "hv_8bit_1080p60.mp4",
        "hv_10bit_1080p30.mkv",
        "hv_4k30.mp4",
        "hv_offsets_3a.mp4",
    ] {
        let file = media(name);
        let p = ff
            .probe(&file.to_string_lossy())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let r = ffprobe_flat(&dir, &file);
        // streams in ffprobe are numbered like ours (container order); find the video one
        let n_streams = r
            .keys()
            .filter_map(|k| k.strip_prefix("streams.stream."))
            .filter_map(|k| k.split('.').next())
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let kind = |i: usize| {
            r.get(&format!("streams.stream.{i}.codec_type"))
                .cloned()
                .unwrap_or_default()
        };
        let v = p
            .video
            .as_ref()
            .unwrap_or_else(|| panic!("{name}: no video stream"));
        let vi = v.stream as usize;
        assert_eq!(kind(vi), "video", "{name}: stream index of the video");
        let get = |i: usize, k: &str| {
            r.get(&format!("streams.stream.{i}.{k}"))
                .cloned()
                .unwrap_or_default()
        };
        assert_eq!(get(vi, "width"), v.size.0.to_string(), "{name}: width");
        assert_eq!(get(vi, "height"), v.size.1.to_string(), "{name}: height");
        assert_eq!(get(vi, "codec_name"), v.codec, "{name}: codec");
        assert_eq!(
            get(vi, "avg_frame_rate"),
            format!("{}/{}", v.fps.0, v.fps.1),
            "{name}: avg_frame_rate"
        );
        let dur: f64 = r["format.duration"].parse().unwrap();
        assert!(
            ((p.duration as f64 / 1e7) - dur).abs() < 0.002,
            "{name}: duration {} vs {dur}",
            p.duration
        );
        let audio_ref: Vec<usize> = (0..n_streams).filter(|i| kind(*i) == "audio").collect();
        assert_eq!(p.audio.len(), audio_ref.len(), "{name}: audio stream count");
        for (a, &i) in p.audio.iter().zip(&audio_ref) {
            assert_eq!(a.stream as usize, i, "{name}: audio stream index");
            assert_eq!(
                get(i, "channels"),
                a.channels.to_string(),
                "{name}: channels"
            );
            assert_eq!(
                get(i, "sample_rate"),
                a.rate.to_string(),
                "{name}: sample rate"
            );
            assert_eq!(get(i, "codec_name"), a.codec, "{name}: audio codec");
            let id = get(i, "id");
            let want: u64 = u64::from_str_radix(id.trim_start_matches("0x"), 16).unwrap_or(0);
            assert_eq!(a.id, want, "{name}: track id {id}");
        }
    }
}

#[test]
#[ignore = "needs the local LGPL FFmpeg build (tools/ffmpeg-lgpl)"]
fn license_and_abi_are_verified_on_load() {
    let ff = Ffmpeg::load(&FfmpegOptions {
        dir: local_dir(),
        hw: HwMode::Software,
    });
    assert!(ff.is_ok(), "{:?}", ff.err());
}
