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
use crate::verify_exact::audio_start_problem;

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Facts of a media file read from the text the verified FFmpeg program prints for `-i file` (stream lines)
// ---------------------------------------------------------------------------------------------------------------------------------------------

// ---------------------------------------------------------------------------------------------------------------------------------------------
// What THIS computer offers (Task 016): version, encoders present, encoders that really start
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// The video encoders MomentForge knows how to drive (the names of the capability table).
const KNOWN_ENCODERS: [&str; 3] = ["h264_nvenc", "hevc_nvenc", "h264_mf"];

/// Version token of the line `ffmpeg version n8.1.3-... Copyright` (empty when the line is not there).
#[must_use]
pub fn parse_version_token(line: &str) -> String {
    line.strip_prefix("ffmpeg version ")
        .and_then(|r| r.split_whitespace().next())
        .unwrap_or_default()
        .to_string()
}

/// Encoder names from the lines of `ffmpeg -encoders` (` V....D h264_nvenc   NVIDIA NVENC H.264 encoder`): the second word of a line whose flags start with `V`/`A`/`S`.
#[must_use]
pub fn parse_encoder_names(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let flags = w.next()?;
            let name = w.next()?;
            (flags.len() == 6 && flags.chars().all(|c| "VAS.FSXBD".contains(c)))
                .then(|| name.to_string())
        })
        .collect()
}

fn run_short(
    tools: &HelperTools,
    args: &[&str],
    timeout: Duration,
    lines: &mut Vec<String>,
) -> Option<HelperEnd> {
    let mut spec = HelperSpec::new(&tools.exe, proc_job::args(args.iter().copied()));
    spec.timeout = Some(timeout);
    spec.max_stdout_bytes = 1024 * 1024;
    run_helper(&spec, &|| false, &mut |l| lines.push(l.to_string()))
        .ok()
        .map(|o| o.end)
}

/// Reads what the verified FFmpeg set and this computer offer: the version, the encoders present, and which of the known encoders really start (a 0.1 s
/// test encode of a generated picture, 3 s limit each). Three short helper runs plus one per present encoder; the result is plain data for
/// [`export_core::caps::Capabilities::resolve`].
#[must_use]
pub fn probe_environment(tools: &HelperTools) -> export_core::caps::Environment {
    let mut env = export_core::caps::Environment::default();
    let mut lines = Vec::new();
    // `-version` prints to stdout; `-hide_banner` is not used here because the first line carries the version
    if run_short(tools, &["-version"], Duration::from_secs(5), &mut lines)
        == Some(HelperEnd::Exited(0))
    {
        env.ffmpeg_version = lines
            .first()
            .map(|l| parse_version_token(l))
            .unwrap_or_default();
    }
    lines.clear();
    if run_short(
        tools,
        &["-hide_banner", "-encoders"],
        Duration::from_secs(5),
        &mut lines,
    ) == Some(HelperEnd::Exited(0))
    {
        env.encoders_present = parse_encoder_names(&lines);
    }
    for name in KNOWN_ENCODERS {
        if !env.encoders_present.iter().any(|n| n == name) {
            continue;
        }
        let mut sink = Vec::new();
        let ok = run_short(
            tools,
            &[
                "-hide_banner",
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=640x360:r=30:d=0.1,format=yuv420p",
                "-frames:v",
                "3",
                "-c:v",
                name,
                "-f",
                "null",
                "-",
            ],
            Duration::from_secs(3),
            &mut sink,
        ) == Some(HelperEnd::Exited(0));
        if ok {
            env.encoders_working.push(name.to_string());
        }
    }
    env
}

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
    match ex.request.audio_mode {
        export_core::request::AudioMode::Mix if !plan.tracks.is_empty() => {
            g.push_str(&mix_graph(plan.tracks.len()));
        }
        // no audio stream: the per-track chains the shared graph builds must still end somewhere (an unconnected output is an error of the filter graph)
        export_core::request::AudioMode::Mix | export_core::request::AudioMode::None => {
            for k in 0..plan.tracks.len() {
                g.push_str(&format!("[aout{k}]anullsink;\n"));
            }
        }
        export_core::request::AudioMode::Separate => {}
    }
    let label = if ex.geometry.scaled {
        "vscaled"
    } else {
        "vout"
    };
    if ex.geometry.scaled {
        g.push_str(&format!(
            "[vout]scale={w}:{h}:flags=lanczos,setsar=1[vscaled];\n",
            w = ex.geometry.width,
            h = ex.geometry.height
        ));
    }
    // the constant-rate conversion is NOT an `fps` filter here: after the merge such a filter loses the last picture (L-105). The conversion is done by the
    // encoder-side sync of FFmpeg (`-fps_mode cfr -r`) and capped at the planned number of pictures (see `export_args`).
    Ok((g, label))
}

/// Ceiling of the peak limiter of a mix (linear, full scale = 1.0). Only a sum above it is attenuated; nothing below it is touched and there is NO
/// normalisation or automatic gain (REQ-EXP-03: the loudness the person set per track is the loudness written).
pub const MIX_LIMIT: f64 = 0.95;

/// The graph part that sums the `n` tracks `[aout0]`..`[aout<n-1>]` (already cut, delayed to their real offsets, padded to the span and gain-scaled by
/// [`exact::filter_graph`]) into `[amix]`: all converted to one format first, summed WITHOUT scaling by the number of inputs, peaks limited.
pub fn mix_graph(n: usize) -> String {
    let mut g = String::new();
    for k in 0..n {
        g.push_str(&format!(
            "[aout{k}]aformat=sample_fmts=fltp:sample_rates={}:channel_layouts=stereo[m{k}];\n",
            export_core::request::MIX_SAMPLE_RATE
        ));
    }
    for k in 0..n {
        g.push_str(&format!("[m{k}]"));
    }
    if n > 1 {
        g.push_str(&format!("amix=inputs={n}:duration=longest:normalize=0,"));
    }
    g.push_str(&format!(
        "alimiter=limit={MIX_LIMIT}:level=0:attack=2:release=50[amix];\n"
    ));
    g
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

/// The inputs of the export plan for the files of an exact save plan: the rounded duration (sizes) AND the exact extent (number of pictures). One function
/// for the window and the tools, so the same selection gives the same plan everywhere (L-105).
#[must_use]
pub fn file_inputs(plan: &ExactSavePlan) -> Vec<export_core::plan::FileInput> {
    plan.files
        .iter()
        .map(|f| export_core::plan::FileInput {
            index: f.index,
            duration_us: (f.duration.as_secs_f64() * 1_000_000.0).round().max(0.0) as u64,
            exact: u128::try_from(f.duration.numer())
                .ok()
                .zip(u128::try_from(f.duration.denom()).ok())
                .map(|(num, den)| export_core::plan::ExactSpan {
                    num,
                    den,
                    source_frames: f.segments.iter().map(|s| s.frames as u64).sum(),
                }),
        })
        .collect()
}

/// Diagnostics (Task 017-R, L-105): when `MF_EXPORT_TRACE_DIR` names an existing folder, the window and the encoder write the exact request, the graph and
/// the process arguments there. Nothing is written otherwise; the variable never changes what is exported.
#[must_use]
pub fn trace_dir() -> Option<PathBuf> {
    std::env::var_os("MF_EXPORT_TRACE_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
}

/// Writes `text` as `<stamp>-<name>` into the trace folder (best effort; a failure to trace never fails an export).
pub fn write_trace(name: &str, text: &str) {
    if let Some(d) = trace_dir() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |t| t.as_millis());
        let _ = std::fs::write(d.join(format!("{stamp}-{name}")), text);
    }
}

/// The request as an argument file for `mf-edittool export --args-file`: one argument per line, ranges as exact fractions of a second (no rounding),
/// every setting of the request, the track choices. Replaying it runs the same planning and encoding code without the window.
#[must_use]
pub fn replay_args_text(
    ffmpeg_dir: &Path,
    input: &Path,
    doc: &edit_core::edl::Document,
    req: &export_core::request::ExportRequest,
    out_dir: &Path,
) -> String {
    use export_core::request::{
        AudioMode, Container, EncoderPreference, FpsChoice, QualityMode, QualityProfile,
        ResolutionChoice, VideoCodec,
    };
    let mut l: Vec<String> = vec![
        "export".into(),
        "--ffmpeg-dir".into(),
        ffmpeg_dir.to_string_lossy().into_owned(),
        "--input".into(),
        input.to_string_lossy().into_owned(),
        "--out-dir".into(),
        out_dir.to_string_lossy().into_owned(),
    ];
    for e in doc.ranges() {
        l.push("--range-exact".into());
        let (s, t) = (e.range.start(), e.range.end());
        l.push(format!(
            "{}/{}-{}/{}",
            s.numer(),
            s.denom(),
            t.numer(),
            t.denom()
        ));
    }
    if matches!(doc.mode(), edit_core::edl::SaveMode::Separate) {
        l.push("--separate".into());
    }
    for t in doc.tracks() {
        if !t.include_in_output {
            l.push("--exclude".into());
            l.push(t.id.clone());
        }
        if (t.preview_gain - 1.0).abs() > f32::EPSILON {
            l.push("--gain".into());
            l.push(format!("{}={}", t.id, t.preview_gain));
        }
        if t.bake_gain {
            l.push("--bake".into());
            l.push(t.id.clone());
        }
    }
    let mut o = |k: &str, v: String| {
        l.push(k.into());
        l.push(v);
    };
    o(
        "--container",
        match req.container {
            Container::Mp4 => "mp4",
            Container::Matroska => "mkv",
            Container::WebM => "webm",
        }
        .into(),
    );
    o(
        "--codec",
        match req.video_codec {
            VideoCodec::H264 => "h264",
            VideoCodec::Hevc => "hevc",
            VideoCodec::Av1 => "av1",
        }
        .into(),
    );
    o(
        "--encoder",
        match req.encoder {
            EncoderPreference::Auto => "auto",
            EncoderPreference::Nvenc => "nvenc",
            EncoderPreference::MediaFoundation => "mf",
        }
        .into(),
    );
    o(
        "--resolution",
        match req.resolution {
            ResolutionChoice::Source => "source".to_string(),
            ResolutionChoice::MaxHeight(h) => h.to_string(),
        },
    );
    o(
        "--fps",
        match req.fps {
            FpsChoice::Source => "source".to_string(),
            FpsChoice::AtMost(n) => n.to_string(),
        },
    );
    match req.quality {
        QualityMode::Preferred(p) => {
            o("--mode", "quality".into());
            o(
                "--profile",
                match p {
                    QualityProfile::High => "high",
                    QualityProfile::Balanced => "balanced",
                    QualityProfile::Compact => "compact",
                }
                .into(),
            );
        }
        QualityMode::TargetBitrate { video_kbps } => {
            o("--mode", "bitrate".into());
            o("--video-kbps", video_kbps.to_string());
        }
        QualityMode::MaxSize(b) => {
            o("--mode", "size".into());
            let n = b.bytes();
            o(
                "--limit",
                format!("{}.{:06}MB", n / 1_000_000, n % 1_000_000),
            );
        }
    }
    o(
        "--audio-mode",
        match req.audio_mode {
            AudioMode::Separate => "separate",
            AudioMode::Mix => "mix",
            AudioMode::None => "none",
        }
        .into(),
    );
    o("--audio-kbps", req.audio_kbps.to_string());
    for (id, k) in &req.audio_overrides {
        o("--audio-kbps-track", format!("{id}={k}"));
    }
    o("--max-attempts", req.max_attempts.to_string());
    let mut s = l.join("\n");
    s.push('\n');
    s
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
    use export_core::request::{AudioMode, Container, VideoCodec};
    let routing = match ex.request.audio_mode {
        AudioMode::Separate => exact::AudioRouting::PerTrack,
        AudioMode::Mix if !plan.tracks.is_empty() => exact::AudioRouting::Mixed,
        AudioMode::Mix | AudioMode::None => exact::AudioRouting::Off,
    };
    let base =
        exact::common_args_routed(prep, plan, file, input, filter_file, final_label, routing);
    let mut a = base;
    // a constant-rate conversion: the encoder-side sync (`cfr`) replaces the pass-through mode of the shared arguments, and the output is capped at the
    // planned number of pictures, ceil(D * R) (never more; fewer is not repaired and fails the check after the save)
    if let FpsPlan::Constant { num, den } = ex.geometry.fps {
        let at = a
            .iter()
            .position(|x| x == "-fps_mode:v")
            .ok_or("the shared arguments have no -fps_mode:v")?;
        a[at + 1] = std::ffi::OsString::from("cfr");
        // the shared arguments pin the encoder time base to the video time base of the SOURCE (right for kept pictures). With `cfr` that pin makes FFmpeg count
        // pictures in those ticks (all 160 pictures within 10 ms); the converted stream uses the natural time base of its own rate
        if let Some(tb) = a.iter().position(|x| x == "-enc_time_base:v") {
            a.drain(tb..=tb + 1);
        }
        a.push(std::ffi::OsString::from("-r:v"));
        a.push(std::ffi::OsString::from(format!("{num}/{den}")));
        a.push(std::ffi::OsString::from("-frames:v"));
        a.push(std::ffi::OsString::from(fp.video_frames.to_string()));
    }
    let mut push = |x: &str| a.push(std::ffi::OsString::from(x));
    for x in video_tail(ex, fp.rate, video_kbps) {
        push(&x);
    }
    // HEVC in MP4 is written as `hvc1` (the sample entry that players and the Windows shell expect), never as the encoder default `hev1`
    if ex.request.video_codec == VideoCodec::Hevc && ex.request.container == Container::Mp4 {
        push("-tag:v");
        push("hvc1");
    }
    if routing == exact::AudioRouting::Off {
        push("-an");
    } else {
        push("-c:a");
        push("aac");
        for (k, t) in ex.audio.iter().enumerate() {
            push(&format!("-b:a:{k}"));
            push(&format!("{}k", t.kbps));
        }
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
    progress: &mut dyn FnMut(f32),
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
            "Plik ma {bytes} B, o {} B więcej niż limit {limit_bytes} B; nie został opublikowany.",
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
    // the frame-by-frame check compares every frame time with the SOURCE time on the MP4 time scale; it needs the planned audio streams one to one.
    // Matroska keeps times in whole milliseconds (so a 30 fps grid is rounded by up to 0.5 ms): it gets the converted-file check below.
    let frame_exact = matches!(ex.geometry.fps, FpsPlan::Passthrough)
        && want_codec == "h264"
        && ex.request.container == export_core::request::Container::Mp4
        && ex.request.audio_mode == export_core::request::AudioMode::Separate;
    let (frames, vdur, adur) = if frame_exact {
        // original frame times: the whole frame-by-frame check
        let c = crate::verify_exact::verify_exact_output_progress(
            ff, tools, path, prep, plan, file, cancel, progress,
        )?;
        (c.video_frames, c.video_duration, c.audio_durations)
    } else {
        verify_converted(ff, tools, path, file, fp.video_frames, ex, cancel, progress)?
    };
    // the closed file must be exactly what was measured and, for a size-limited export, still within the limit when it is published
    let after = std::fs::metadata(path)
        .map_err(|e| format!("cannot read the written file: {e}"))?
        .len();
    if after != bytes {
        return Err(format!(
            "the file changed while it was being checked ({bytes} -> {after} bytes)"
        ));
    }
    if let RateControl::SizeLimited { limit_bytes, .. } = fp.rate
        && after > limit_bytes
    {
        return Err(format!(
            "Plik ma {after} B, o {} B więcej niż limit {limit_bytes} B; nie został opublikowany.",
            after - limit_bytes
        ));
    }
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

/// The number of pictures of a written file must equal the planned number EXACTLY (no tolerance: one picture too few is a lost picture, L-105).
pub(crate) fn check_picture_count(written: usize, planned: usize) -> Result<(), String> {
    if written == planned {
        Ok(())
    } else {
        Err(format!(
            "{written} pictures were written, {planned} planned"
        ))
    }
}

/// Check of a file whose frame times were converted (constant rate) or whose codec is not the frame-checked H.264 path.
#[allow(clippy::too_many_arguments)]
fn verify_converted(
    ff: &Ffmpeg,
    tools: &HelperTools,
    path: &Path,
    file: &ExactFilePlan,
    planned_frames: u64,
    ex: &ExportPlan,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f32),
) -> Result<(usize, Time, Vec<Time>), String> {
    let out = ff
        .scan(&path.to_string_lossy(), cancel, MAX_SCAN_PACKETS)
        .map_err(|e| format!("the written file cannot be read back: {e}"))?;
    let want_streams = 1 + ex.audio.len();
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
    // EXACT count (L-105): the plan defines the number of pictures (`export_core::plan`: the source pictures when kept, ceil(D * R) when converted) and the
    // file must contain exactly that many. The earlier one-picture tolerance hid a lost last picture.
    let planned = usize::try_from(planned_frames).unwrap_or(usize::MAX);
    check_picture_count(v.packets.len(), planned)?;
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
        // the audio stream must START with the pictures (the AAC priming is trimmed by the edit list; D-097 sets the limit at 10 ms); a shifted track is refused
        if let Some(start) = audio_start_problem(a0, a.time_base, Time::from_ticks(first, vtb)) {
            return Err(format!(
                "audio track {} starts {start} ms after the first picture (expected: the trimmed priming of the codec, D-097)",
                k + 1
            ));
        }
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
    // L-109: the pictures a DECODER produces must be the planned ones (the packets of a file are not what a player shows: L-108); this also decodes every
    // stream of the file to the end, and any decoder message fails the check
    let total_us = file.duration.as_secs_f64() * 1_000_000.0;
    let decoded = exact::decode_count(tools, path, total_us, None, cancel, progress)?;
    let decoded = usize::try_from(decoded).unwrap_or(usize::MAX);
    if decoded != v.packets.len() {
        return Err(format!(
            "the file has {} video packets but a decoder produces {decoded} pictures (a picture is hidden)",
            v.packets.len()
        ));
    }
    check_picture_count(decoded, planned)?;
    Ok((decoded, dur, audio))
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
    /// The accepted file is being verified (decoded to the end).
    Validating {
        /// Output file.
        file: usize,
        /// Progress of the decode in thousandths (0..=1000).
        permille: u16,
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
                // the helper has exited: the file is closed. MP4: the last picture must be visible to a player (L-108), so the file is rewritten by a stream copy
                if ex.request.container == export_core::request::Container::Mp4 {
                    exact::remux_mp4(tools, tmp, hang_timeout, &|| c.is_cancelled())?;
                }
                // the size of the file is what a person will see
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
            (status.borrow_mut())(ExportStatus::Validating {
                file: i,
                permille: 0,
            });
            let mut last_permille = 0u16;
            let check = verify_export_output(
                ff,
                tools,
                tmp,
                &opened.prepared,
                plan,
                &plan.files[i],
                ex,
                &|| cancel.is_cancelled(),
                &mut |f| {
                    let p = (f.clamp(0.0, 1.0) * 1000.0) as u16;
                    if p >= last_permille.saturating_add(10) {
                        last_permille = p;
                        (status.borrow_mut())(ExportStatus::Validating {
                            file: i,
                            permille: p,
                        });
                    }
                },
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
        if trace_dir().is_some() {
            let fp = &ex.files[file.index];
            let segs: Vec<String> = file
                .segments
                .iter()
                .map(|s| {
                    format!(
                        "  frames={} first_rank={} first_pts={} last_rank={} last_pts={} requested=[{}/{} .. {}/{}] span_ticks=[{}, {}] out_start={}/{}",
                        s.frames,
                        s.first_frame.rank,
                        s.first_frame.pts,
                        s.last_frame.rank,
                        s.last_frame.pts,
                        s.requested.start().numer(),
                        s.requested.start().denom(),
                        s.requested.end().numer(),
                        s.requested.end().denom(),
                        s.start_ticks,
                        s.end_ticks,
                        s.out_start.numer(),
                        s.out_start.denom()
                    )
                })
                .collect();
            let argv: Vec<String> = args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            write_trace(
                &format!(
                    "attempt-file{}-kbps{}.txt",
                    file.index,
                    video_kbps.unwrap_or(0)
                ),
                &format!(
                    "planned_video_frames={}\nplanned_duration_us={}\nfile_duration={}/{}\nsegments:\n{}\nfps_plan={:?}\nvideo_kbps={:?}\ntool={}\nargs:\n{}\n--- graph ---\n{}\n",
                    fp.video_frames,
                    fp.duration_us,
                    file.duration.numer(),
                    file.duration.denom(),
                    segs.join("\n"),
                    ex.geometry.fps,
                    video_kbps,
                    tools.exe.display(),
                    argv.join("\n"),
                    std::fs::read_to_string(&filter_file).unwrap_or_default()
                ),
            );
        }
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

    /// L-105 (EXP-L105-06, the check itself): a lost picture, an extra picture and the old "one picture of tolerance" cases are all refused.
    #[test]
    fn the_picture_count_must_match_exactly() {
        assert!(check_picture_count(200, 200).is_ok());
        assert_eq!(
            check_picture_count(199, 200).unwrap_err(),
            "199 pictures were written, 200 planned"
        );
        assert!(check_picture_count(201, 200).is_err());
        assert!(check_picture_count(0, 1).is_err());
        // the case of the window (277 written, 279 planned) and the one that the old tolerance accepted (199 for 200)
        assert!(check_picture_count(277, 279).is_err());
    }

    /// L-105: the plan inputs carry the exact extent (a fraction) and the picture count of the file, in one place for the window and the tools.
    #[test]
    fn file_inputs_carry_the_exact_extent() {
        use edit_core::edl::RangeId;
        use edit_core::exact::ExactSegment;
        use edit_core::index::FrameRef;
        use edit_core::range::TimeRange;
        let t = |n: i64, d: i64| Time::new(i128::from(n), i128::from(d)).unwrap();
        let seg = |id: u32, frames: usize, a: Time, b: Time, at: Time| ExactSegment {
            range_id: RangeId(id),
            requested: TimeRange::new(a, b).unwrap(),
            first_frame: FrameRef {
                decode_index: 0,
                rank: 0,
                pts: 0,
            },
            last_frame: FrameRef {
                decode_index: 0,
                rank: frames - 1,
                pts: 0,
            },
            frames,
            start: a,
            end: b,
            start_ticks: 0,
            end_ticks: 0,
            out_start: at,
            start_delta: Time::ZERO,
            end_delta: Time::ZERO,
        };
        // 120 + 80 pictures of a 30 fps source: 4 s + 8/3 s = 20/3 s
        let plan = ExactSavePlan {
            files: vec![ExactFilePlan {
                index: 0,
                of: 1,
                segments: vec![
                    seg(1, 120, t(7, 3), t(19, 3), Time::ZERO),
                    seg(2, 80, t(23, 3), t(31, 3), t(4, 1)),
                ],
                duration: t(20, 3),
            }],
            tracks: vec![],
            video_base: TimeBase::new(1, 15360).unwrap(),
            frame_exact: true,
        };
        let f = file_inputs(&plan);
        assert_eq!(f.len(), 1);
        assert_eq!(
            f[0].duration_us, 6_666_667,
            "the rounded duration is only for sizes"
        );
        let x = f[0].exact.expect("exact extent");
        assert_eq!((x.num, x.den, x.source_frames), (20, 3, 200));
    }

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
