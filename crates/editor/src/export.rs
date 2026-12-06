//! Export executor (Task 015, Phase 05-A): runs an [`export_core::plan::ExportPlan`] through the SAME pipeline as the exact save of Phase 04-B
//! (ADR 0026/0027/0031/0032): the helper process in a Job Object, a temporary file of our own, read-back verification, publication without overwriting.
//! This module adds only what is new: the output geometry and frame-rate filters, the rate control of the three quality modes, per-track audio bit
//! rates, the bounded size-correction loop (the closed temporary file is MEASURED before it may be published) and the verification of a file that
//! was scaled or converted to a constant frame rate.
//!
//! A file above the limit is never published as a success: the loop either ends with a file whose measured size is within the limit or with no file.

use std::path::{Path, PathBuf};
use std::time::Duration;

use edit_core::exact::{ExactFilePlan, ExactSavePlan};
use edit_core::recovery::{Owner, Registry};
use edit_core::savesafe::{CancelToken, Progress, SaveJob, SaveOutcome, run_save};
use edit_core::time::{Rounding, Time, TimeBase};
use export_core::caps::{EncoderId, Source, SourceAudio, SourceVideo};
use export_core::controller::{Decision, GiveUp, SizeController};
use export_core::geometry::FpsPlan;
use export_core::plan::{ExportPlan, MIN_VIDEO_KBPS, RateControl};
use player_ffmpeg::Ffmpeg;
use player_ffmpeg::mux::StreamKind;
use proc_job::{HelperEnd, HelperSpec, run_helper};

use crate::disk;
use crate::exact::{self, HelperTools};
use crate::facts::{MAX_SCAN_PACKETS, Prepared};
use crate::save::Opened;

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Facts of a media file read from the text the verified FFmpeg program prints for `-i file` (stream lines)
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// One stream as the FFmpeg program describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamFacts {
    /// `true` = video, `false` = audio.
    pub video: bool,
    /// Codec name (`h264`, `hevc`, `aac` ...).
    pub codec: String,
    /// Pixel format (`yuv420p`, `yuv420p10le` ...), video only.
    pub pix_fmt: Option<String>,
    /// Colour description inside the parentheses after the pixel format (`tv, bt709, progressive`), video only.
    pub color: Option<String>,
    /// Width and height, video only.
    pub size: Option<(u32, u32)>,
    /// Average frame rate (`fps` field), video only.
    pub fps: Option<f64>,
    /// Sample rate, audio only.
    pub sample_rate: Option<u32>,
    /// Channels (`stereo` = 2 ...), audio only.
    pub channels: Option<u16>,
}

fn split_top_level(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out
}

fn channels_of(word: &str) -> Option<u16> {
    match word {
        "mono" => Some(1),
        "stereo" => Some(2),
        "5.1" | "5.1(side)" => Some(6),
        "7.1" => Some(8),
        other => other
            .strip_suffix(" channels")
            .and_then(|n| n.trim().parse().ok()),
    }
}

/// Parses the stream lines of `ffmpeg -i`: `Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 1920x1080 ...`.
#[must_use]
pub fn parse_stream_lines(text: &str) -> Vec<StreamFacts> {
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if !l.starts_with("Stream #") {
            continue;
        }
        let (video, rest) = if let Some((_, r)) = l.split_once(": Video: ") {
            (true, r)
        } else if let Some((_, r)) = l.split_once(": Audio: ") {
            (false, r)
        } else {
            continue;
        };
        let parts = split_top_level(rest);
        let codec = parts
            .first()
            .and_then(|p| p.split_whitespace().next())
            .unwrap_or("")
            .to_string();
        let mut f = StreamFacts {
            video,
            codec,
            pix_fmt: None,
            color: None,
            size: None,
            fps: None,
            sample_rate: None,
            channels: None,
        };
        for (i, p) in parts.iter().enumerate().skip(1) {
            if video {
                if let Some((w, h)) = p
                    .split_whitespace()
                    .next()
                    .and_then(|t| t.split_once('x'))
                    .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
                {
                    f.size = Some((w, h));
                } else if let Some(n) = p.strip_suffix(" fps") {
                    f.fps = n.trim().parse().ok();
                } else if i == 1 && f.pix_fmt.is_none() {
                    // the pixel format is always the second field: `yuv420p(tv, bt709, progressive)`
                    let (name, color) = match p.split_once('(') {
                        Some((n, c)) => (n.trim(), Some(c.trim_end_matches(')').to_string())),
                        None => (p.trim(), None),
                    };
                    f.pix_fmt = Some(name.to_string());
                    f.color = color;
                }
            } else if let Some(n) = p.strip_suffix(" Hz") {
                f.sample_rate = n.trim().parse().ok();
            } else if let Some(c) = channels_of(p) {
                f.channels = Some(c);
            }
        }
        out.push(f);
    }
    out
}

/// Bits per colour component implied by a pixel-format name.
#[must_use]
pub fn bit_depth_of(pix_fmt: &str) -> u8 {
    if pix_fmt.contains("p010") || pix_fmt.contains("10le") || pix_fmt.contains("10be") {
        10
    } else if pix_fmt.contains("12le") || pix_fmt.contains("12be") {
        12
    } else {
        8
    }
}

/// True for the 4:2:0 family (`yuv420p`, `yuvj420p`, `nv12`, `p010`).
#[must_use]
pub fn is_420(pix_fmt: &str) -> bool {
    pix_fmt.starts_with("yuv420")
        || pix_fmt.starts_with("yuvj420")
        || pix_fmt == "nv12"
        || pix_fmt.starts_with("p010")
}

/// Rational frame rate from the printed decimal: the broadcast rates by their exact fractions, whole numbers as they are, otherwise thousandths.
#[must_use]
pub fn fps_ratio(x: f64) -> (u32, u32) {
    for (num, den) in [
        (24_000u32, 1001u32),
        (30_000, 1001),
        (48_000, 1001),
        (60_000, 1001),
        (120_000, 1001),
    ] {
        if (x - f64::from(num) / f64::from(den)).abs() < 0.006 {
            return (num, den);
        }
    }
    if (x - x.round()).abs() < 0.005 {
        return (x.round() as u32, 1);
    }
    ((x * 1000.0).round() as u32, 1000)
}

/// Runs the verified FFmpeg program on `path` (read only, `file:` protocol only) and returns the streams it describes.
pub fn probe_streams(
    tools: &HelperTools,
    path: &Path,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<StreamFacts>, String> {
    let mut p = std::ffi::OsString::from("file:");
    p.push(path.as_os_str());
    let args = vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-protocol_whitelist".into(),
        "file".into(),
        "-i".into(),
        p,
    ];
    let mut spec = HelperSpec::new(&tools.exe, args);
    spec.max_stdout_bytes = 64 * 1024;
    spec.timeout = Some(Duration::from_secs(60));
    let o = run_helper(&spec, cancel, &mut |_| {})?;
    // the program has no output file and ends with an error code by design; only the stream lines matter
    let streams = parse_stream_lines(&o.stderr_tail);
    if streams.is_empty() {
        return Err("the file's streams could not be read".into());
    }
    Ok(streams)
}

/// Frame-time facts of the source index: `(is_variable, peak_fps_milli)`.
fn timing_of(prep: &Prepared) -> (bool, Option<u32>) {
    let v = &prep.facts.video;
    let n = v.len();
    let mut pts: Vec<i64> = (0..n)
        .filter_map(|r| v.frame_by_rank(r))
        .map(|f| f.pts)
        .collect();
    pts.sort_unstable();
    let mut min = i64::MAX;
    let mut max = 0i64;
    for w in pts.windows(2) {
        let d = w[1] - w[0];
        if d > 0 {
            min = min.min(d);
            max = max.max(d);
        }
    }
    if min == i64::MAX || min <= 0 {
        return (false, None);
    }
    let variable = max - min > 1 && max * 100 > min * 105;
    let base = v.base();
    let peak = (f64::from(base.den()) / (f64::from(base.num()) * min as f64) * 1000.0).round();
    (variable, Some(peak as u32))
}

/// The source as the export model sees it, from the scan (timing, tracks) and the streams the FFmpeg program describes (picture format, size).
pub fn source_for_export(prep: &Prepared, streams: &[StreamFacts]) -> Result<Source, String> {
    let v = streams
        .iter()
        .find(|s| s.video)
        .ok_or("the file has no video stream")?;
    let (w, h) = v.size.ok_or("the video size is unknown")?;
    let pix = v.pix_fmt.clone().unwrap_or_default();
    let color = v.color.clone().unwrap_or_default();
    let hdr =
        color.contains("smpte2084") || color.contains("arib-std-b67") || color.contains("bt2020");
    let (variable, peak) = timing_of(prep);
    let fps = fps_ratio(v.fps.ok_or("the frame rate is unknown")?);
    let audio: Vec<SourceAudio> = prep
        .track_ids()
        .into_iter()
        .map(|id| {
            let rate = prep
                .facts
                .audio
                .iter()
                .find(|a| a.id() == id)
                .map(|a| a.base().den())
                .unwrap_or(48_000);
            SourceAudio {
                id,
                sample_rate: rate,
                channels: 2,
            }
        })
        .collect();
    Ok(Source {
        video: SourceVideo {
            codec: v.codec.clone(),
            width: w,
            height: h,
            bit_depth: bit_depth_of(&pix),
            hdr,
            chroma_420: is_420(&pix),
            fps,
            variable_rate: variable,
            peak_fps_milli: if variable { peak } else { None },
        },
        audio,
    })
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Filter graph and command line
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// The filter graph of one output file: the exact-save graph, then (only when the plan asks for it) the scale and the constant-rate conversion.
/// Returns the graph and the label of the final video stream.
pub fn export_filter_graph(
    prep: &Prepared,
    plan: &ExactSavePlan,
    file: &ExactFilePlan,
    ex: &ExportPlan,
) -> Result<(String, &'static str), String> {
    let mut g = exact::filter_graph(prep, plan, file)?;
    let mut label = "vout";
    if ex.geometry.scaled {
        g.push_str(&format!(
            "[{label}]scale={w}:{h}:flags=lanczos,setsar=1[vscaled];\n",
            w = ex.geometry.width,
            h = ex.geometry.height
        ));
        label = "vscaled";
    }
    if let FpsPlan::Constant { num, den } = ex.geometry.fps {
        g.push_str(&format!("[{label}]fps={num}/{den}[vconst];\n"));
        label = "vconst";
    }
    Ok((g, label))
}

/// Encoder arguments for the video rate control of `rate` with the bit rate `video_kbps` for size-limited / target modes.
fn video_tail(ex: &ExportPlan, rate: RateControl, video_kbps: Option<u32>) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut p = |x: &str| a.push(x.to_string());
    match ex.encoder.id {
        EncoderId::H264Nvenc | EncoderId::HevcNvenc => {
            let name = ex.encoder.id.ffmpeg_name();
            for x in [
                "-pix_fmt", "yuv420p", "-c:v", name, "-preset", "p5", "-tune", "hq", "-rc", "vbr",
            ] {
                p(x);
            }
            if ex.encoder.id == EncoderId::H264Nvenc {
                p("-profile:v");
                p("high");
            }
            match rate {
                RateControl::Quality { cq, maxrate_kbps } => {
                    p("-cq");
                    p(&cq.min(51).to_string());
                    p("-b:v");
                    p("0");
                    p("-maxrate");
                    p(&format!("{maxrate_kbps}k"));
                    p("-bufsize");
                    p(&format!("{}k", maxrate_kbps.saturating_mul(2)));
                }
                RateControl::Bitrate { video_kbps: k } => {
                    p("-b:v");
                    p(&format!("{k}k"));
                    p("-maxrate");
                    p(&format!("{}k", k.saturating_mul(3) / 2));
                    p("-bufsize");
                    p(&format!("{}k", k.saturating_mul(3)));
                }
                RateControl::SizeLimited {
                    initial_video_kbps, ..
                } => {
                    let k = video_kbps.unwrap_or(initial_video_kbps);
                    // a tight cap above the average (15 %) and a two-pass-in-the-encoder mode: the aim is a size close to the plan, not peak quality
                    p("-b:v");
                    p(&format!("{k}k"));
                    p("-maxrate");
                    p(&format!("{}k", k.saturating_mul(115) / 100));
                    p("-bufsize");
                    p(&format!("{}k", k.saturating_mul(2)));
                    p("-multipass");
                    p("fullres");
                }
            }
        }
        EncoderId::H264Mf => {
            for x in [
                "-pix_fmt",
                "nv12",
                "-c:v",
                "h264_mf",
                "-hw_encoding",
                "1",
                "-rate_control",
                "quality",
            ] {
                p(x);
            }
            if let RateControl::Quality { cq, .. } = rate {
                let q = 100 - u32::from(cq.min(51)) * 100 / 51;
                p("-quality");
                p(&q.to_string());
            }
        }
    }
    a
}

/// The helper command line of output file `file_index` of the export. `video_kbps` overrides the first rate of a size-limited export (a retry).
#[allow(clippy::too_many_arguments)] // one flat call per attempt
pub fn export_args(
    prep: &Prepared,
    plan: &ExactSavePlan,
    file: &ExactFilePlan,
    ex: &ExportPlan,
    input: &Path,
    filter_file: &Path,
    output: &Path,
    video_kbps: Option<u32>,
    final_label: &str,
) -> Result<Vec<std::ffi::OsString>, String> {
    let fp = ex
        .files
        .get(file.index)
        .ok_or("the export plan has no such file")?;
    // everything up to the encoder choice is the exact save's own argument list: inputs with their seeks, the graph file, the maps, tags, timing
    let base = exact::common_args(prep, plan, file, input, filter_file, final_label);
    let mut a = base;
    let mut push = |x: &str| a.push(std::ffi::OsString::from(x));
    for x in video_tail(ex, fp.rate, video_kbps) {
        push(&x);
    }
    push("-c:a");
    push("aac");
    for (k, t) in ex.audio.iter().enumerate() {
        push(&format!("-b:a:{k}"));
        push(&format!("{}k", t.kbps));
    }
    push("-f");
    push(ex.request.container.muxer());
    a.push(std::ffi::OsString::from(format!(
        "file:{}",
        output.display()
    )));
    Ok(a)
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Verification of the written file
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// What the check of an exported file saw.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportCheck {
    /// File size.
    pub bytes: u64,
    /// Pictures in the file.
    pub video_frames: usize,
    /// Picture span.
    pub video_duration: Time,
    /// Audio track durations.
    pub audio_durations: Vec<Time>,
    /// Picture size as the FFmpeg program describes it.
    pub size: (u32, u32),
    /// Payload of all video packets (bytes).
    pub video_payload: u64,
    /// Payload of all audio packets (bytes).
    pub audio_payload: u64,
    /// Everything else in the file (headers, sample tables): measured, not estimated.
    pub container_overhead: u64,
}

fn tb(t: (i32, i32)) -> Result<TimeBase, String> {
    TimeBase::new(
        u32::try_from(t.0).map_err(|_| "negative time base")?,
        u32::try_from(t.1).map_err(|_| "negative time base")?,
    )
    .map_err(|e| e.to_string())
}

fn ms(t: Time) -> i64 {
    t.to_ticks(TimeBase::MILLIS, Rounding::Nearest)
        .unwrap_or(i64::MAX)
}

/// Measures the closed temporary file: size and the payload of each stream (packet sizes), so that the container overhead is a measured number.
pub fn measure_file(
    ff: &Ffmpeg,
    path: &Path,
    cancel: &dyn Fn() -> bool,
) -> Result<(u64, u64, u64, u64), String> {
    let bytes = std::fs::metadata(path)
        .map_err(|e| format!("cannot read the written file: {e}"))?
        .len();
    let out = ff
        .scan(&path.to_string_lossy(), cancel, MAX_SCAN_PACKETS)
        .map_err(|e| format!("the written file cannot be read back: {e}"))?;
    let (mut v, mut a) = (0u64, 0u64);
    for s in &out.streams {
        let sum: u64 = s
            .packets
            .iter()
            .map(|p| u64::try_from(p.size).unwrap_or(0))
            .sum();
        match s.kind {
            StreamKind::Video => v += sum,
            StreamKind::Audio => a += sum,
            StreamKind::Other(_) => {}
        }
    }
    Ok((bytes, v, a, bytes.saturating_sub(v + a)))
}

/// Verifies an exported file against the plan. A file with the original frame times (no constant-rate conversion) gets the full frame-by-frame check of the
/// exact save; a converted one is checked for its streams, frame count, duration and a clean decode. In both cases the picture size is compared with the
/// plan and, for a size-limited export, the size with the limit: THIS is the last gate before publication.
#[allow(clippy::too_many_arguments)]
pub fn verify_export_output(
    ff: &Ffmpeg,
    tools: &HelperTools,
    path: &Path,
    prep: &Prepared,
    plan: &ExactSavePlan,
    file: &ExactFilePlan,
    ex: &ExportPlan,
    cancel: &dyn Fn() -> bool,
) -> Result<ExportCheck, String> {
    let fp = ex
        .files
        .get(file.index)
        .ok_or("the export plan has no such file")?;
    let (bytes, vpay, apay, overhead) = measure_file(ff, path, cancel)?;
    if let RateControl::SizeLimited { limit_bytes, .. } = fp.rate
        && bytes > limit_bytes
    {
        return Err(format!(
            "the file has {bytes} bytes, {} over the limit of {limit_bytes}",
            bytes - limit_bytes
        ));
    }
    let facts = probe_streams(tools, path, cancel)?;
    let vf = facts
        .iter()
        .find(|s| s.video)
        .ok_or("the written file has no video")?;
    let size = vf.size.ok_or("the written picture has no size")?;
    if size != (ex.geometry.width, ex.geometry.height) {
        return Err(format!(
            "the picture is {}x{}, {}x{} were planned",
            size.0, size.1, ex.geometry.width, ex.geometry.height
        ));
    }
    let want_codec = match ex.request.video_codec {
        export_core::request::VideoCodec::H264 => "h264",
        export_core::request::VideoCodec::Hevc => "hevc",
        export_core::request::VideoCodec::Av1 => "av1",
    };
    if vf.codec != want_codec {
        return Err(format!(
            "the video is {}, {want_codec} was planned",
            vf.codec
        ));
    }
    let (frames, vdur, adur) = if matches!(ex.geometry.fps, FpsPlan::Passthrough)
        && want_codec == "h264"
    {
        // original frame times: the whole frame-by-frame check
        let c =
            crate::verify_exact::verify_exact_output(ff, tools, path, prep, plan, file, cancel)?;
        (c.video_frames, c.video_duration, c.audio_durations)
    } else {
        verify_converted(ff, tools, path, plan, file, fp.video_frames, ex, cancel)?
    };
    Ok(ExportCheck {
        bytes,
        video_frames: frames,
        video_duration: vdur,
        audio_durations: adur,
        size,
        video_payload: vpay,
        audio_payload: apay,
        container_overhead: overhead,
    })
}

/// Check of a file whose frame times were converted (constant rate) or whose codec is not the frame-checked H.264 path.
#[allow(clippy::too_many_arguments)]
fn verify_converted(
    ff: &Ffmpeg,
    tools: &HelperTools,
    path: &Path,
    plan: &ExactSavePlan,
    file: &ExactFilePlan,
    planned_frames: u64,
    ex: &ExportPlan,
    cancel: &dyn Fn() -> bool,
) -> Result<(usize, Time, Vec<Time>), String> {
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
    if v.kind != StreamKind::Video {
        return Err("the first stream is not video".into());
    }
    // a constant rate drops frames at the boundary by rounding: one frame of tolerance either way
    let planned = usize::try_from(planned_frames).unwrap_or(usize::MAX);
    if v.packets.len().abs_diff(planned) > 1 {
        return Err(format!(
            "{} pictures were written, {planned} planned",
            v.packets.len()
        ));
    }
    let vtb = tb(v.time_base)?;
    let first = v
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
    let dur = Time::from_ticks(end, vtb)
        .checked_sub(Time::from_ticks(first, vtb))
        .ok_or("time overflow")?;
    let frame_ms = match ex.geometry.fps {
        FpsPlan::Constant { num, den } => i64::from(den) * 1000 / i64::from(num.max(1)) + 1,
        FpsPlan::Passthrough => 40,
    };
    let diff = dur.checked_sub(file.duration).ok_or("time overflow")?;
    if ms(diff).abs() > 2 * frame_ms {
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
        if ms(d).abs() > 100 {
            return Err(format!(
                "audio track {} lasts {} ms, {} ms were planned",
                k + 1,
                ms(ad),
                ms(file.duration)
            ));
        }
        audio.push(ad);
    }
    let mut spec = HelperSpec::new(&tools.exe, exact::decode_check_args(path));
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
    Ok((v.packets.len(), dur, audio))
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// The executor
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// What the executor tells the interface while it works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportStatus {
    /// An encode starts.
    Encoding {
        /// Output file.
        file: usize,
        /// 1-based attempt.
        attempt: u8,
        /// Attempts allowed.
        of: u8,
        /// Video rate asked from the encoder (size-limited mode).
        video_kbps: Option<u32>,
    },
    /// The closed file was measured.
    Measured {
        /// Output file.
        file: usize,
        /// Attempt.
        attempt: u8,
        /// Size of the temporary file.
        bytes: u64,
        /// The limit, if any.
        limit: Option<u64>,
    },
    /// The accepted file is being verified.
    Validating {
        /// Output file.
        file: usize,
    },
}

/// One encode.
#[derive(Debug, Clone, PartialEq)]
pub struct AttemptRecord {
    /// Output file.
    pub file: usize,
    /// 1-based attempt.
    pub attempt: u8,
    /// Video rate asked (size-limited mode).
    pub video_kbps: Option<u32>,
    /// Size of the closed temporary file.
    pub bytes: u64,
    /// Picture payload of it.
    pub video_payload: u64,
    /// Audio payload of it.
    pub audio_payload: u64,
    /// Container overhead, measured.
    pub container_overhead: u64,
    /// Seconds the encoder ran.
    pub seconds: f64,
}

/// What an export wrote.
#[derive(Debug)]
pub struct ExportReport {
    /// Published files and the error that stopped the job, if any.
    pub outcome: SaveOutcome,
    /// Verified facts of every published file.
    pub files: Vec<(PathBuf, ExportCheck)>,
    /// Every encode of the job, in order (also those of a file that was finally refused).
    pub attempts: Vec<AttemptRecord>,
    /// Why a size-limited file was refused, if it was.
    pub gave_up: Option<(usize, GiveUp)>,
}

/// Runs the export. `status` receives progress of the whole job; `progress` the fraction of the current encode.
#[allow(clippy::too_many_arguments)] // one flat call per export
pub fn export_save(
    ff: &Ffmpeg,
    tools: &HelperTools,
    opened: &Opened,
    plan: &ExactSavePlan,
    ex: &ExportPlan,
    out_dir: &Path,
    names: &[String],
    hang_timeout: Option<Duration>,
    cancel: &CancelToken,
    registry: Option<(&Registry, Owner)>,
    status: &mut dyn FnMut(ExportStatus),
    progress: &mut dyn FnMut(Progress),
) -> Result<ExportReport, String> {
    let estimates: Vec<u64> = ex.files.iter().map(|f| f.size.upper_bound_bytes).collect();
    let attempts: std::cell::RefCell<Vec<AttemptRecord>> = std::cell::RefCell::new(Vec::new());
    let checks: std::cell::RefCell<Vec<Option<ExportCheck>>> =
        std::cell::RefCell::new(vec![None; plan.files.len()]);
    let gave_up: std::cell::RefCell<Option<(usize, GiveUp)>> = std::cell::RefCell::new(None);
    let status = std::cell::RefCell::new(status);
    let sj = SaveJob {
        guard: &opened.guard,
        dir: out_dir,
        names,
        estimated_bytes: &estimates,
        cancel,
        registry,
    };
    let input = opened.guard.path().to_path_buf();
    let max_attempts = ex
        .request
        .max_attempts
        .clamp(1, export_core::request::MAX_ATTEMPTS);
    let outcome = run_save(
        &sj,
        &|d| disk::free_bytes(d),
        &mut |i, tmp, c, prog| {
            let file = &plan.files[i];
            let fp = &ex.files[i];
            let mut ctl = match fp.rate {
                RateControl::SizeLimited { limit_bytes, .. } => Some(SizeController::new(
                    limit_bytes,
                    max_attempts,
                    MIN_VIDEO_KBPS,
                )),
                _ => None,
            };
            let mut kbps = match fp.rate {
                RateControl::SizeLimited {
                    initial_video_kbps, ..
                } => Some(initial_video_kbps),
                _ => None,
            };
            let mut attempt: u8 = 0;
            loop {
                attempt += 1;
                (status.borrow_mut())(ExportStatus::Encoding {
                    file: i,
                    attempt,
                    of: if ctl.is_some() { max_attempts } else { 1 },
                    video_kbps: kbps,
                });
                let run = run_attempt(
                    tools,
                    prep_of(opened),
                    plan,
                    file,
                    ex,
                    &input,
                    tmp,
                    kbps,
                    hang_timeout,
                    &|| c.is_cancelled(),
                    prog,
                )?;
                match run.end {
                    HelperEnd::Exited(0) => {}
                    HelperEnd::Cancelled => return Err("cancelled".to_string()),
                    HelperEnd::TimedOut => {
                        return Err("the encoder did not finish in time and was stopped".into());
                    }
                    HelperEnd::OutputLimit => {
                        return Err("the encoder produced too much output and was stopped".into());
                    }
                    HelperEnd::Exited(code) => {
                        return Err(format!(
                            "the encoder stopped with code {code}: {}",
                            run.stderr_tail
                                .lines()
                                .rfind(|l| !l.trim().is_empty())
                                .unwrap_or("no message")
                        ));
                    }
                }
                // the helper has exited: the file is closed; its size is what a person will see
                let (bytes, vpay, apay, over) = measure_file(ff, tmp, &|| c.is_cancelled())?;
                attempts.borrow_mut().push(AttemptRecord {
                    file: i,
                    attempt,
                    video_kbps: kbps,
                    bytes,
                    video_payload: vpay,
                    audio_payload: apay,
                    container_overhead: over,
                    seconds: run.seconds,
                });
                let limit = match fp.rate {
                    RateControl::SizeLimited { limit_bytes, .. } => Some(limit_bytes),
                    _ => None,
                };
                (status.borrow_mut())(ExportStatus::Measured {
                    file: i,
                    attempt,
                    bytes,
                    limit,
                });
                let Some(ctl) = ctl.as_mut() else {
                    return Ok(());
                };
                let used = kbps.unwrap_or(0);
                match ctl.record(
                    used,
                    bytes,
                    Some(apay + over),
                    fp.budget.map_or(0, |b| b.audio_bytes + b.container_bytes),
                ) {
                    Decision::Accept => return Ok(()),
                    Decision::Retry { video_kbps } => kbps = Some(video_kbps),
                    Decision::GiveUp(g) => {
                        let text = g.explain();
                        *gave_up.borrow_mut() = Some((i, g));
                        return Err(text);
                    }
                }
            }
        },
        &mut |i, tmp| {
            (status.borrow_mut())(ExportStatus::Validating { file: i });
            let check = verify_export_output(
                ff,
                tools,
                tmp,
                &opened.prepared,
                plan,
                &plan.files[i],
                ex,
                &|| cancel.is_cancelled(),
            )?;
            checks.borrow_mut()[i] = Some(check);
            Ok(())
        },
        progress,
    );
    let checks = checks.into_inner();
    let mut files = Vec::new();
    for (i, p) in outcome.published.iter().enumerate() {
        if let Some(Some(c)) = checks.get(i) {
            files.push((p.clone(), c.clone()));
        }
    }
    Ok(ExportReport {
        outcome,
        files,
        attempts: attempts.into_inner(),
        gave_up: gave_up.into_inner(),
    })
}

fn prep_of(o: &Opened) -> &Prepared {
    &o.prepared
}

struct AttemptRun {
    end: HelperEnd,
    stderr_tail: String,
    seconds: f64,
}

#[allow(clippy::too_many_arguments)]
fn run_attempt(
    tools: &HelperTools,
    prep: &Prepared,
    plan: &ExactSavePlan,
    file: &ExactFilePlan,
    ex: &ExportPlan,
    input: &Path,
    output: &Path,
    video_kbps: Option<u32>,
    hang_timeout: Option<Duration>,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f32),
) -> Result<AttemptRun, String> {
    let (graph, label) = export_filter_graph(prep, plan, file, ex)?;
    let work = std::env::temp_dir().join(format!(
        "mf-exact-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir(&work).map_err(|e| format!("cannot create the work folder: {e}"))?;
    let filter_file = work.join("graph.txt");
    let result = (|| {
        std::fs::write(&filter_file, graph)
            .map_err(|e| format!("cannot write the filter graph: {e}"))?;
        let args = export_args(
            prep,
            plan,
            file,
            ex,
            input,
            &filter_file,
            output,
            video_kbps,
            label,
        )?;
        let mut spec = HelperSpec::new(&tools.exe, args);
        spec.timeout = hang_timeout;
        let total_us = file.duration.as_secs_f64() * 1_000_000.0;
        let started = std::time::Instant::now();
        let outcome = run_helper(&spec, cancel, &mut |l| {
            if let Some(v) = l.strip_prefix("out_time_us=")
                && let Ok(us) = v.trim().parse::<f64>()
                && total_us > 0.0
            {
                progress((us / total_us).clamp(0.0, 1.0) as f32);
            }
        })?;
        Ok(AttemptRun {
            end: outcome.end,
            stderr_tail: outcome.stderr_tail,
            seconds: started.elapsed().as_secs_f64(),
        })
    })();
    // only the folder created above (name and location checked)
    if work.starts_with(std::env::temp_dir())
        && work
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("mf-exact-"))
    {
        let _ = std::fs::remove_dir_all(&work);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    const H264_LINE: &str = "  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 1920x1080 [SAR 1:1 DAR 16:9], 12039 kb/s, 60 fps, 60 tbr, 15360 tbn (default)";
    const HEVC10_LINE: &str = "  Stream #0:0: Video: hevc (Main 10), yuv420p10le(tv, bt2020nc/bt2020/smpte2084), 3840x2160, 59.94 fps, 59.94 tbr, 1k tbn";
    const AAC_LINE: &str = "  Stream #0:1[0x2](eng): Audio: aac (LC) (mp4a / 0x6134706D), 48000 Hz, stereo, fltp, 160 kb/s (default)";

    #[test]
    fn parses_an_h264_video_line_with_commas_inside_parentheses() {
        let s = parse_stream_lines(H264_LINE);
        assert_eq!(s.len(), 1);
        let v = &s[0];
        assert!(v.video);
        assert_eq!(v.codec, "h264");
        assert_eq!(v.pix_fmt.as_deref(), Some("yuv420p"));
        assert_eq!(v.size, Some((1920, 1080)));
        assert_eq!(v.fps, Some(60.0));
        assert_eq!(bit_depth_of("yuv420p"), 8);
        assert!(is_420("yuv420p"));
    }

    #[test]
    fn recognises_ten_bit_hdr_and_non_420() {
        let s = parse_stream_lines(HEVC10_LINE);
        let v = &s[0];
        assert_eq!(v.codec, "hevc");
        assert_eq!(v.pix_fmt.as_deref(), Some("yuv420p10le"));
        assert_eq!(bit_depth_of(v.pix_fmt.as_deref().unwrap()), 10);
        assert!(v.color.as_deref().unwrap().contains("smpte2084"));
        assert_eq!(v.size, Some((3840, 2160)));
        assert!(!is_420("yuv444p"));
        assert!(is_420("yuvj420p"));
    }

    #[test]
    fn parses_audio_lines_and_ignores_other_text() {
        let text = format!(
            "Input #0, mov,mp4, from 'x':\n  Metadata:\n    title : a, b\n{H264_LINE}\n{AAC_LINE}\n  Stream #0:2: Data: bin_data\nAt least one output file must be specified"
        );
        let s = parse_stream_lines(&text);
        assert_eq!(s.len(), 2);
        assert!(!s[1].video);
        assert_eq!(s[1].codec, "aac");
        assert_eq!(s[1].sample_rate, Some(48_000));
        assert_eq!(s[1].channels, Some(2));
    }

    #[test]
    fn frame_rates_become_exact_fractions() {
        assert_eq!(fps_ratio(59.94), (60_000, 1001));
        assert_eq!(fps_ratio(29.97), (30_000, 1001));
        assert_eq!(fps_ratio(23.976), (24_000, 1001));
        assert_eq!(fps_ratio(60.0), (60, 1));
        assert_eq!(fps_ratio(30.0), (30, 1));
        assert_eq!(fps_ratio(47.5), (47_500, 1000));
    }
}
