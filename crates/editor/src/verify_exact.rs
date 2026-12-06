//! Verification of an exact-save file before it is published (Task 014). It does not trust the helper's exit code, the size or the container's
//! declared length: the file is re-opened by the demuxer, the streams, codecs, the number of pictures and the real durations of the picture and of every
//! audio track are compared with the plan, and the whole file is decoded once (any decoder error refuses the file).
//! Which picture sits where is checked by the scenario scripts (EDIT-15…17), which read the frame number from the pictures themselves.

use std::path::Path;

use edit_core::exact::{ExactFilePlan, ExactSavePlan};
use edit_core::time::{Time, TimeBase};
use player_ffmpeg::Ffmpeg;
use player_ffmpeg::mux::StreamKind;
use proc_job::{HelperEnd, HelperSpec, run_helper};

use crate::exact::HelperTools;
use crate::facts::{MAX_SCAN_PACKETS, Prepared};

/// Tolerance of the picture duration: the planned frame times are exact integers of the video time base, so only the container's tick rounding may differ.
const VIDEO_TOLERANCE_MS: i64 = 2;
/// First picture of the file must not start later than this (an MP4 may carry an edit list for the B-frame delay).
const START_TOLERANCE_MS: i64 = 100;
/// Audio duration tolerance: the AAC encoder's priming and padding (two 1024-sample frames at the lowest supported rate, 8 kHz → 256 ms; at 48 kHz 43 ms).
const AUDIO_TOLERANCE_MS: i64 = 100;

/// What the check saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactCheck {
    /// Pictures in the file.
    pub video_frames: usize,
    /// First picture time.
    pub first_video_pts: Time,
    /// Picture span (first picture start → end of the last one).
    pub video_duration: Time,
    /// Audio track durations (packet span), in file order.
    pub audio_durations: Vec<Time>,
    /// File size.
    pub bytes: u64,
    /// The full decode reported no error.
    pub decode_clean: bool,
}

fn tb(t: (i32, i32)) -> Result<TimeBase, String> {
    TimeBase::new(
        u32::try_from(t.0).map_err(|_| "negative time base")?,
        u32::try_from(t.1).map_err(|_| "negative time base")?,
    )
    .map_err(|e| e.to_string())
}

fn ms(t: Time) -> i64 {
    t.to_ticks(TimeBase::MILLIS, edit_core::time::Rounding::Nearest)
        .unwrap_or(i64::MAX)
}

/// Checks `path` against the plan of output file `file`.
pub fn verify_exact_output(
    ff: &Ffmpeg,
    tools: &HelperTools,
    path: &Path,
    prep: &Prepared,
    plan: &ExactSavePlan,
    file: &ExactFilePlan,
    cancel: &dyn Fn() -> bool,
) -> Result<ExactCheck, String> {
    let bytes = std::fs::metadata(path)
        .map_err(|e| format!("cannot read the written file: {e}"))?
        .len();
    if bytes == 0 {
        return Err("the written file is empty".into());
    }
    let out = ff
        .scan(&path.to_string_lossy(), cancel, MAX_SCAN_PACKETS)
        .map_err(|e| format!("the written file cannot be read back: {e}"))?;
    let want_streams = 1 + plan.tracks.len();
    if out.streams.len() != want_streams {
        return Err(format!(
            "expected {want_streams} streams, the file has {}",
            out.streams.len()
        ));
    }
    let v = &out.streams[0];
    if v.kind != StreamKind::Video || v.codec != "h264" {
        return Err(format!(
            "the first stream is {} instead of h264 video",
            v.codec
        ));
    }
    let expect_frames: usize = file.segments.iter().map(|s| s.frames).sum();
    if v.packets.len() != expect_frames {
        return Err(format!(
            "{} pictures were written, {expect_frames} planned",
            v.packets.len()
        ));
    }
    let vtb = tb(v.time_base)?;
    let min = v
        .packets
        .iter()
        .filter_map(|p| p.pts)
        .min()
        .ok_or("the video has no timestamps")?;
    let end = v
        .packets
        .iter()
        .filter_map(|p| p.pts.map(|t| t + p.duration))
        .max()
        .ok_or("the video has no timestamps")?;
    let first = Time::from_ticks(min, vtb);
    let dur = Time::from_ticks(end, vtb)
        .checked_sub(first)
        .ok_or("time overflow")?;
    if ms(first) > START_TOLERANCE_MS {
        return Err(format!(
            "the first picture is at {} ms, not at the start",
            ms(first)
        ));
    }
    // EVERY picture time is checked against the plan: the pictures of the file, sorted by time, must be the planned frames at the planned places
    // (output time = segment start in the file + frame time - segment start in the source), within one millisecond
    let mut expected: Vec<Time> = Vec::with_capacity(expect_frames);
    for seg in &file.segments {
        for r in seg.first_frame.rank..=seg.last_frame.rank {
            let f = prep
                .facts
                .video
                .frame_by_rank(r)
                .ok_or("a planned frame is not in the source index")?;
            expected.push(
                seg.out_start
                    .checked_add(
                        Time::from_ticks(f.pts, plan.video_base)
                            .checked_sub(seg.start)
                            .ok_or("time overflow")?,
                    )
                    .ok_or("time overflow")?,
            );
        }
    }
    let mut actual: Vec<i64> = v.packets.iter().filter_map(|p| p.pts).collect();
    actual.sort_unstable();
    if actual.len() != expected.len() {
        return Err("a picture has no timestamp".into());
    }
    for (n, (a, e)) in actual.iter().zip(&expected).enumerate() {
        let d = Time::from_ticks(*a, vtb)
            .checked_sub(*e)
            .ok_or("time overflow")?;
        if ms(d).abs() > VIDEO_TOLERANCE_MS {
            return Err(format!(
                "picture {n} is at {} ms, {} ms were planned",
                ms(Time::from_ticks(*a, vtb)),
                ms(*e)
            ));
        }
    }
    // how long the LAST picture is shown depends on what the muxer writes as the duration of the last sample: the total span may differ by at most the
    // planned duration of that picture
    let last_seg = file.segments.last().ok_or("the plan has no segment")?;
    let last_len = last_seg
        .end
        .checked_sub(Time::from_ticks(last_seg.last_frame.pts, plan.video_base))
        .ok_or("time overflow")?;
    let tol = ms(last_len).max(VIDEO_TOLERANCE_MS);
    let diff = dur.checked_sub(file.duration).ok_or("time overflow")?;
    if ms(diff).abs() > tol {
        return Err(format!(
            "the picture lasts {} ms, {} ms were planned",
            ms(dur),
            ms(file.duration)
        ));
    }
    if v.packets.first().is_some_and(|p| !p.key) {
        return Err("the file does not start with a key frame".into());
    }
    let mut audio = Vec::new();
    for (k, a) in out.streams[1..].iter().enumerate() {
        if a.kind != StreamKind::Audio || a.codec != "aac" {
            return Err(format!(
                "stream {} is {} instead of aac audio",
                k + 1,
                a.codec
            ));
        }
        let atb = tb(a.time_base)?;
        let a0 = a
            .packets
            .iter()
            .filter_map(|p| p.pts)
            .min()
            .ok_or("an audio track has no timestamps")?;
        let a1 = a
            .packets
            .iter()
            .filter_map(|p| p.pts.map(|t| t + p.duration))
            .max()
            .ok_or("an audio track has no timestamps")?;
        let ad = Time::from_ticks(a1, atb)
            .checked_sub(Time::from_ticks(a0, atb))
            .ok_or("time overflow")?;
        let d = ad.checked_sub(file.duration).ok_or("time overflow")?;
        if ms(d).abs() > AUDIO_TOLERANCE_MS {
            return Err(format!(
                "audio track {} lasts {} ms, {} ms were planned",
                k + 1,
                ms(ad),
                ms(file.duration)
            ));
        }
        audio.push(ad);
    }
    let mut spec = HelperSpec::new(&tools.exe, crate::exact::decode_check_args(path));
    spec.max_stdout_bytes = 64 * 1024;
    let o = run_helper(&spec, cancel, &mut |_| {})?;
    match o.end {
        HelperEnd::Exited(0) if o.stderr_tail.trim().is_empty() => {}
        HelperEnd::Cancelled => return Err("cancelled".into()),
        HelperEnd::Exited(0) => {
            return Err(format!(
                "the decoder reports problems in the written file: {}",
                o.stderr_tail.lines().next().unwrap_or("")
            ));
        }
        other => return Err(format!("the decode check failed: {other:?}")),
    }
    Ok(ExactCheck {
        video_frames: v.packets.len(),
        first_video_pts: first,
        video_duration: dur,
        audio_durations: audio,
        bytes,
        decode_clean: true,
    })
}
