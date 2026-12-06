//! Verification of an exact-save file before it is published (Task 014). It does not trust the helper's exit code, the size or the container's
//! declared length: the file is re-opened by the demuxer, the streams, codecs, the number of pictures and the real durations of the picture and of every
//! audio track are compared with the plan, and the whole file is decoded once (any decoder error refuses the file).
//! Which picture sits where is checked by the scenario scripts (EDIT-15…17), which read the frame number from the pictures themselves.

use std::path::Path;

use edit_core::exact::{ExactFilePlan, ExactSavePlan};
use edit_core::time::{Time, TimeBase};
use player_ffmpeg::Ffmpeg;
use player_ffmpeg::mux::StreamKind;

use crate::exact::HelperTools;
use crate::facts::{MAX_SCAN_PACKETS, Prepared};

/// Tolerance of the picture duration: the planned frame times are exact integers of the video time base, so only the container's tick rounding may differ.
const VIDEO_TOLERANCE_MS: i64 = 2;
/// First picture of the file must not start later than this (an MP4 may carry an edit list for the B-frame delay).
const START_TOLERANCE_MS: i64 = 100;
/// Where an audio stream may START relative to the first picture (Task 017-T, D-097). Two different things are kept apart:
/// the START OF THE STREAM (the PTS of its first packet), the PTS of a packet, and the START OF THE REAL SIGNAL after decoding.
/// * The engine fills the start of a late track with real silence, so the stream of EVERY track begins at the first picture; the signal of a late track
///   sits later INSIDE the stream (the plan: `max(0, offset - segment start)`).
/// * An AAC stream in MP4 (time base = sample rate) starts with one priming frame of 1024 samples that the edit list trims: its first packet is stamped
///   `-1024` ticks (-21.3 ms at 48 kHz). That is the EXPECTED start. A first packet at 0 means the priming is not trimmed: the signal is one frame (21-23 ms)
///   late (the defect of the withdrawn D-093). A stream whose first packet is far from that is shifted.
/// * A stream with a millisecond time base (Matroska) carries no priming in its stamps: the start must lie within -25..+10 ms (rounding, B-frame edit).
///
/// The tolerance around the expected MP4 start is 5 ms (container rounding is 1 ms). A shift INSIDE a stream (same packet times, different signal) is not
/// visible in packets: `scripts/task017t-pub-checks.ps1` measures decoded tones against the plan.
const AUDIO_PRIMING_SAMPLES: i64 = 1024;
const AUDIO_START_TOLERANCE_MS: i64 = 5;
/// Millisecond-time-base streams: allowed start window relative to the first picture.
const AUDIO_START_MS_BASE_WINDOW: (i64, i64) = (-25, 10);

/// The first audio packet of a track (`a0` in the track's time base `atb`) against the first picture `first`: `None` when the start is as expected,
/// else the measured start in milliseconds.
pub fn audio_start_problem(a0: i64, atb: (i32, i32), first: Time) -> Option<i64> {
    let Ok(base) = tb(atb) else {
        return Some(i64::MAX);
    };
    let start = ms(Time::from_ticks(a0, base).checked_sub(first)?);
    if atb.0 == 1 && atb.1 >= 8000 {
        // sample-rate time base: the trimmed AAC priming frame is part of the stamps
        let priming = ms(Time::from_ticks(AUDIO_PRIMING_SAMPLES, base));
        ((start + priming).abs() > AUDIO_START_TOLERANCE_MS).then_some(start)
    } else {
        (start < AUDIO_START_MS_BASE_WINDOW.0 || start > AUDIO_START_MS_BASE_WINDOW.1)
            .then_some(start)
    }
}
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
    verify_exact_output_progress(ff, tools, path, prep, plan, file, cancel, &mut |_| {})
}

/// [`verify_exact_output`] with the progress (`0.0..=1.0`) of the final full decode.
#[allow(clippy::too_many_arguments)] // the same flat inputs as the function it extends, plus the progress
pub fn verify_exact_output_progress(
    ff: &Ffmpeg,
    tools: &HelperTools,
    path: &Path,
    prep: &Prepared,
    plan: &ExactSavePlan,
    file: &ExactFilePlan,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f32),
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
        // the stream of every track starts with the first picture (silence is part of the stream, D-097)
        if let Some(start) = audio_start_problem(a0, a.time_base, first) {
            return Err(format!(
                "audio track {} starts {start} ms after the first picture (expected: the trimmed priming of the codec, D-097)",
                k + 1
            ));
        }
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
    // L-109: a full decode of the closed file; the pictures a decoder produces are the planned ones (a hidden picture, L-108, is refused)
    let total_us = file.duration.as_secs_f64() * 1_000_000.0;
    let decoded = crate::exact::decode_count(tools, path, total_us, None, cancel, progress)?;
    if usize::try_from(decoded).unwrap_or(usize::MAX) != expect_frames {
        return Err(format!(
            "a decoder produces {decoded} pictures from the written file, {expect_frames} planned (packets: {})",
            v.packets.len()
        ));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn picture_start() -> Time {
        Time::from_ticks(0, TimeBase::new(1, 15360).unwrap())
    }

    #[test]
    fn a_trimmed_aac_priming_frame_is_the_expected_mp4_start() {
        // the first packet is stamped -1024 ticks (-21.3 ms at 48 kHz) and the edit list trims it
        assert_eq!(
            audio_start_problem(-1024, (1, 48000), picture_start()),
            None
        );
        assert_eq!(
            audio_start_problem(-1024, (1, 44100), picture_start()),
            None
        );
    }

    #[test]
    fn an_untrimmed_priming_frame_or_a_shifted_stream_is_refused() {
        // first packet at 0: the priming is not trimmed, the signal is one frame late (the withdrawn D-093)
        assert_eq!(audio_start_problem(0, (1, 48000), picture_start()), Some(0));
        // a stream that starts 278 ms late, or a hundred milliseconds early
        assert_eq!(
            audio_start_problem(13344, (1, 48000), picture_start()),
            Some(278)
        );
        assert!(audio_start_problem(-4800, (1, 48000), picture_start()).is_some());
    }

    #[test]
    fn a_millisecond_time_base_has_no_priming_in_its_stamps() {
        assert_eq!(audio_start_problem(0, (1, 1000), picture_start()), None);
        assert_eq!(audio_start_problem(-3, (1, 1000), picture_start()), None);
        assert_eq!(
            audio_start_problem(278, (1, 1000), picture_start()),
            Some(278)
        );
        assert!(audio_start_problem(-40, (1, 1000), picture_start()).is_some());
    }
}
