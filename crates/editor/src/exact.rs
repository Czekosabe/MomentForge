//! Exact save (Task 014, Phase 04-B): the selected ranges are DECODED, cut to the frame, joined on one timeline and RE-ENCODED (H.264 + AAC).
//!
//! The work is done by the local FFmpeg command-line program as a helper process ([`proc_job`]): a crash or a hang of the encoder cannot take the
//! application down, the process is killed with its job on cancel/timeout/close. Arguments are passed as a list, never through a shell; the input is
//! opened with the `file:` protocol only (`-protocol_whitelist file`), so file contents cannot make FFmpeg open a network address; the filter graph is
//! written to a small file of our own (no length limit of the command line); only the pinned, verified FFmpeg binaries are started
//! (see [`HELPER_PINS`]).
//!
//! Frame accuracy: every segment is its own input seeked a little before the segment (`-ss`, with `-copyts` so timestamps stay on the source clock),
//! cut by `trim=start_pts:end_pts` in the video time base (exact integers from the plan, no decimal times) and the audio by `atrim` in sample ticks.
//! All tracks of a segment are shifted by the SAME start, so the offsets between video and audio tracks are kept; a track that starts later (or has
//! a hole) gets real silence, and every segment's audio is forced to exactly the length of its picture before the segments are concatenated.

use export_core::lang::MsgLang;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use edit_core::exact::{ExactFilePlan, ExactSavePlan, ExactSegment};
use edit_core::recovery::{Owner, Registry};
use edit_core::savesafe::{CancelToken, Progress, SaveJob, SaveOutcome, run_save};
use edit_core::time::{Rounding, Time, TimeBase};
use player_ffmpeg::Ffmpeg;
use player_ffmpeg::ffi::{PinnedFile, canonical_dll_dir, verify_pinned};
use proc_job::{HelperEnd, HelperSpec, run_helper};

use crate::disk;
use crate::facts::Prepared;
use crate::save::Opened;

/// SHA-256 of every file of the FFmpeg build that `ffmpeg.exe` (the helper) loads from its own folder. The four libraries of the in-process loader are
/// pinned in `player_ffmpeg::ffi::PINNED_DLLS` (same hashes); this list adds the program and the other three libraries. `scripts/check-ffmpeg-native.ps1`
/// cross-checks all of them with Windows' own hash.
pub const HELPER_PINS: [(&str, &str); 8] = [
    (
        "ffmpeg.exe",
        "FBA2D2584579A961C879D58491D572FC805CEB60C67C959C4C0D8405D1A65CB9",
    ),
    (
        "avutil-60.dll",
        "0B1870622B21D574C1A3A47E4D3F8CD60A01F699C2EEFB8ED6A1798E641E107D",
    ),
    (
        "swresample-6.dll",
        "A2678653B0111DA64B1514A995265CE0F7B055C7B71AADE6D293D1C8FD38FA16",
    ),
    (
        "avcodec-62.dll",
        "20C9273F71FD94BB9B55B6F57493101C1BF211A02A4B987E77E4707D9EEF0DA0",
    ),
    (
        "avformat-62.dll",
        "B8CD8FB5ED6CD12825B1C4BD2B5F62F04120A8214EE6A969B861F0F40CD56C04",
    ),
    (
        "avdevice-62.dll",
        "8CF5D055FD305A9A201246463C7659A3619813B0FAA2619D5E536A4CEF1E3051",
    ),
    (
        "avfilter-11.dll",
        "A9AF0928A3B91D8D53F1EC230E3772BC2BA76A742DA70AF6D5EA2DF974C99339",
    ),
    (
        "swscale-9.dll",
        "97587940FA9003E2B245B8B5FEA040C57C0DD1561CFA05B0CD0E93B29A4AAD28",
    ),
];

/// The video encoders the exact save can use (both are H.264, both from the verified LGPL FFmpeg build).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExactEncoder {
    /// NVIDIA hardware encoder.
    Nvenc,
    /// Media Foundation encoder (hardware use is up to the system; NOT demonstrated on the test machine).
    MediaFoundation,
}

impl ExactEncoder {
    /// FFmpeg encoder name.
    #[must_use]
    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            ExactEncoder::Nvenc => "h264_nvenc",
            ExactEncoder::MediaFoundation => "h264_mf",
        }
    }
}

/// How the exact save encodes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactSettings {
    /// Video encoder.
    pub encoder: ExactEncoder,
    /// Constant-quality target, FFmpeg's `cq` scale (lower = better, 0..=51). NVENC: used as is. Media Foundation: mapped to its 0..=100 quality.
    pub quality: u8,
    /// Upper bound of the video bit rate (Mbit/s): quality-controlled VBR, never constant-bit-rate filler.
    pub max_video_mbps: u32,
    /// Audio bit rate per track (kbit/s).
    pub audio_kbps: u32,
    /// Seconds of silence of the whole helper (hang guard); `None` = none.
    pub hang_timeout: Option<Duration>,
}

impl Default for ExactSettings {
    fn default() -> Self {
        ExactSettings {
            encoder: ExactEncoder::Nvenc,
            quality: 21,
            max_video_mbps: 40,
            audio_kbps: 160,
            hang_timeout: None,
        }
    }
}

/// The format of the files an exact save will write, shown to the user BEFORE saving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFormat {
    /// Container (`mp4` / `matroska`), the same family as the source.
    pub container: &'static str,
    /// Video codec (`h264`).
    pub video_codec: &'static str,
    /// Encoder.
    pub encoder: &'static str,
    /// Audio codec (`aac`).
    pub audio_codec: &'static str,
    /// Number of audio tracks written.
    pub audio_tracks: usize,
    /// Plain-language rate control description.
    pub rate_control: String,
}

/// Why an exact save cannot be done at all with this source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsupported {
    /// The source video is not H.264 (the default scope of the exact save; no silent change of codec).
    SourceCodec(String),
    /// The container is not MP4/MOV or Matroska.
    Container(&'static str),
    /// An output file would be built from more ranges than one helper run can open ([`MAX_SEGMENTS_PER_FILE`]).
    TooManyRanges(usize),
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unsupported::SourceCodec(c) => write!(
                f,
                "exact save supports H.264 sources in this version; this file is {c} (not verified for the exact save: use the export, which re-encodes HEVC to H.264 or HEVC, or the fast save)"
            ),
            Unsupported::Container(c) => {
                write!(f, "exact save does not support the container '{c}'")
            }
            Unsupported::TooManyRanges(n) => write!(
                f,
                "one output file can be built from at most {MAX_SEGMENTS_PER_FILE} ranges ({n} selected); save as separate clips or in several steps"
            ),
        }
    }
}

impl Unsupported {
    /// The message in the language the caller names (`Display` is the English one).
    #[must_use]
    pub fn text(&self, lang: MsgLang) -> String {
        if lang == MsgLang::En {
            return self.to_string();
        }
        match self {
            Unsupported::SourceCodec(c) => format!(
                "zapis dokładny obsługuje w tej wersji źródła H.264; ten plik to {c} (niezweryfikowane dla zapisu dokładnego: użyj eksportu, który koduje HEVC ponownie do H.264 lub HEVC, albo zapisu szybkiego)"
            ),
            Unsupported::Container(c) => format!("zapis dokładny nie obsługuje kontenera „{c}”"),
            Unsupported::TooManyRanges(n) => format!(
                "jeden plik wynikowy może powstać najwyżej z {MAX_SEGMENTS_PER_FILE} zakresów (wybrano {n}); zapisz osobne klipy albo w kilku krokach"
            ),
        }
    }
}

/// Checks that the exact save can handle `prep` and describes what it will write.
pub fn planned_format(
    prep: &Prepared,
    plan: &ExactSavePlan,
    s: &ExactSettings,
) -> Result<PlannedFormat, Unsupported> {
    let codec = prep.video_scan().codec.clone();
    if codec != "h264" {
        return Err(Unsupported::SourceCodec(codec));
    }
    if let Some(n) = plan
        .files
        .iter()
        .map(|f| f.segments.len())
        .find(|n| *n > MAX_SEGMENTS_PER_FILE)
    {
        return Err(Unsupported::TooManyRanges(n));
    }
    let container = match prep.out_format {
        "mp4" => "mp4",
        "matroska" => "matroska",
        other => {
            return Err(Unsupported::Container(match other {
                "webm" => "webm",
                _ => "other",
            }));
        }
    };
    Ok(PlannedFormat {
        container,
        video_codec: "h264",
        encoder: s.encoder.ffmpeg_name(),
        audio_codec: "aac",
        audio_tracks: plan.tracks.len(),
        rate_control: match s.encoder {
            ExactEncoder::Nvenc => format!(
                "quality-controlled variable bit rate (target quality {}, at most {} Mbit/s), audio {} kbit/s per track",
                s.quality, s.max_video_mbps, s.audio_kbps
            ),
            ExactEncoder::MediaFoundation => format!(
                "quality mode of the Media Foundation encoder (quality {}); this encoder has no upper bit-rate limit, audio {} kbit/s per track",
                100 - u32::from(s.quality.min(51)) * 100 / 51,
                s.audio_kbps
            ),
        },
    })
}

fn ticks(t: Time, base: TimeBase, r: Rounding) -> Result<i64, String> {
    t.to_ticks(base, r).map_err(|e| e.to_string())
}

/// `seconds` of `t` as a decimal with microseconds, rounded DOWN (for a seek position that must not be after the wanted instant).
fn seek_seconds(t: Time) -> String {
    let us = t.to_ticks(
        TimeBase::new(1, 1_000_000).unwrap_or(TimeBase::MILLIS),
        Rounding::Floor,
    );
    let us = us.unwrap_or(0).max(0);
    format!("{}.{:06}", us / 1_000_000, us % 1_000_000)
}

/// Where the decoder is started for a segment: the PTS of a clean start at or before the first frame, one millisecond earlier (a seek lands on a key
/// frame at or before this instant; frames before the instant are dropped, so the instant must not be later than the first wanted frame).
fn seek_position(prep: &Prepared, seg: &ExactSegment) -> Time {
    let v = &prep.facts.video;
    let start = v
        .decode_start_for(seg.first_frame.decode_index)
        .map_or(seg.start, |d| v.pts_time(d));
    let start = if start < seg.start { start } else { seg.start };
    start
        .checked_sub(Time::from_millis(1))
        .unwrap_or(Time::ZERO)
        .max(Time::ZERO)
}

/// Most ranges one output file may be built from: every range is an open input with its own decoder, so the number is bounded.
pub const MAX_SEGMENTS_PER_FILE: usize = 64;

/// The frame rate of a source whose pictures are spaced by EXACTLY the same number of ticks everywhere (presentation order), as a reduced fraction.
/// `None` for anything else (variable rate, a single picture, timestamps rounded to milliseconds): a rate is never guessed.
#[must_use]
pub fn strict_constant_rate(prep: &Prepared) -> Option<(u32, u32)> {
    let v = &prep.facts.video;
    let mut pts: Vec<i64> = (0..v.len())
        .filter_map(|r| v.frame_by_rank(r))
        .map(|f| f.pts)
        .collect();
    if pts.len() < 2 {
        return None;
    }
    pts.sort_unstable();
    let step = pts[1] - pts[0];
    if step <= 0 || pts.windows(2).any(|w| w[1] - w[0] != step) {
        return None;
    }
    let base = v.base();
    let (num, den) = (u64::from(base.den()), u64::from(base.num()) * step as u64);
    let g = gcd(num, den);
    let (num, den) = (num / g, den / g);
    // a plausible rate only (1..=1000 fps)
    (den > 0 && num >= den && num <= 1000 * den)
        .then(|| u32::try_from(num).ok().zip(u32::try_from(den).ok()))
        .flatten()
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a.max(1) } else { gcd(b, a % b) }
}

/// The audio filters that cut one track to one range, put it at the segment's start, fill the gaps with silence and force the exact length.
///
/// The filter graph of an audio input runs in sample ticks (1/sample rate), so a time base that IS a sample rate (MP4: 1/48000) gives exact integer cuts
/// (`start_pts`, in samples). A coarse base (Matroska: 1/1000, milliseconds) is NOT the filter's base: the same numbers would be read as samples and cut
/// 48 times too early, leaving a fraction of a second of audio (Task 024: every export from a Matroska source failed its own audio check). For a coarse
/// base the cut is stated in seconds (`start`/`end`, `PTS-<s>/TB`), which the filters convert with the real base; nothing else changes.
fn audio_cut(
    abase: TimeBase,
    start: Time,
    end: Time,
    dur: Time,
    gain: &str,
) -> Result<String, String> {
    if abase.den() >= 8000 {
        let a0 = ticks(start, abase, Rounding::Nearest)?;
        let a1 = ticks(end, abase, Rounding::Nearest)?;
        let len = ticks(dur, abase, Rounding::Nearest)?;
        return Ok(format!(
            "atrim=start_pts={a0}:end_pts={a1},asetpts=PTS-{a0},aresample=async=1:first_pts=0,apad,atrim=end_pts={len}{gain},asetpts=N/SR/TB"
        ));
    }
    let nano = TimeBase::new(1, 1_000_000_000).map_err(|e| e.to_string())?;
    let secs = |t: Time| -> Result<String, String> {
        let n = ticks(t, nano, Rounding::Nearest)?.max(0);
        Ok(format!("{}.{:09}", n / 1_000_000_000, n % 1_000_000_000))
    };
    let (s0, s1, len) = (secs(start)?, secs(end)?, secs(dur)?);
    Ok(format!(
        "atrim=start={s0}:end={s1},asetpts=PTS-{s0}/TB,aresample=async=1:first_pts=0,apad,atrim=end={len}{gain},asetpts=N/SR/TB"
    ))
}
/// The filter graph of one output file (see the module documentation). Pure: no I/O.
///
/// Video: every segment is cut by `trim` and moved to its planned place on the output timeline (`setpts`), then the segments are merged by `interleave`
/// (ordering by timestamp, nothing is estimated). The `concat` filter is NOT used for video: it estimates how long the last picture of a segment is shown
/// as the MEAN picture interval of the segment, which moves everything after it when a segment has a stall (variable frame rate).
/// Audio: every track of a segment is cut, put at the segment's own start, filled with real silence where the track has no samples, forced to exactly the
/// length of the picture span, and the segments of a track are joined by `concat` (audio lengths are exact sample counts, nothing to estimate).
pub fn filter_graph(
    prep: &Prepared,
    plan: &ExactSavePlan,
    file: &ExactFilePlan,
) -> Result<String, String> {
    if file.segments.is_empty() || file.segments.len() > MAX_SEGMENTS_PER_FILE {
        return Err(format!(
            "an output file needs between 1 and {MAX_SEGMENTS_PER_FILE} ranges (it has {})",
            file.segments.len()
        ));
    }
    let vbase = plan.video_base;
    let n = file.segments.len();
    let t = plan.tracks.len();
    let mut g = String::new();
    // L-92 / L-105: the merged picture stream must STATE its frame rate (otherwise the encoder gives the last packet a few ticks). `fps` states it, but an `fps`
    // placed AFTER the merge loses the last picture whenever the selection ends before the end of the source (the merge does not carry the end of the stream,
    // so the final picture has no end to be shown until: 199 of 200 pictures were written). Each segment still knows where it ends (`trim`), so the rate is
    // stated on the segments, BEFORE the merge: a source of exactly evenly spaced pictures is unchanged by it (every picture is already on the grid).
    let label_rate = if n > 1 {
        strict_constant_rate(prep)
    } else {
        None
    };
    for (i, seg) in file.segments.iter().enumerate() {
        let out0 = ticks(seg.out_start, vbase, Rounding::Nearest)?;
        let label = if n == 1 {
            "vout".to_string()
        } else {
            format!("v{i}")
        };
        let state_rate = label_rate.map_or(String::new(), |(num, den)| {
            format!(",fps={num}/{den}:eof_action=pass")
        });
        g.push_str(&format!(
            "[{i}:{vs}]trim=start_pts={a}:end_pts={b},setpts=PTS-{a}+{out0}{state_rate}[{label}];\n",
            vs = prep.video_stream,
            a = seg.start_ticks,
            b = seg.end_ticks,
        ));
        let dur = seg.duration();
        for (k, track) in plan.tracks.iter().enumerate() {
            let si = prep
                .stream_of(&track.id)
                .ok_or_else(|| format!("track {} is not in the source", track.id))?;
            // audio ticks = samples; the sample rate comes from the audio index when there is one, otherwise from the stream time base
            let abase = prep
                .facts
                .audio
                .iter()
                .find(|a| a.id() == track.id)
                .map(edit_core::index::AudioIndex::base)
                .or_else(|| {
                    prep.stream(si).and_then(|s| {
                        u32::try_from(s.time_base.0)
                            .ok()
                            .zip(u32::try_from(s.time_base.1).ok())
                            .and_then(|(n, d)| TimeBase::new(n, d).ok())
                    })
                })
                .ok_or("unknown audio time base")?;
            let gain = if (track.gain - 1.0).abs() > f32::EPSILON {
                format!(",volume={:.6}", track.gain)
            } else {
                String::new()
            };
            let cut = audio_cut(abase, seg.start, seg.end, dur, &gain)?;
            let label = if n == 1 {
                format!("aout{k}")
            } else {
                format!("a{i}_{k}")
            };
            g.push_str(&format!("[{i}:{si}]{cut}[{label}];\n"));
        }
    }
    if n > 1 {
        for i in 0..n {
            g.push_str(&format!("[v{i}]"));
        }
        g.push_str(&format!("interleave=n={n}[vout];\n"));
        for k in 0..t {
            for i in 0..n {
                g.push_str(&format!("[a{i}_{k}]"));
            }
            g.push_str(&format!("concat=n={n}:v=0:a=1[aout{k}];\n"));
        }
    }
    Ok(g)
}

/// The part of the helper command line that every output has in common: the inputs with their seeks, the filter graph file, the stream maps (`final_label` is
/// the video label the graph ends with), the tags copied from the source, the timing and the key-frame interval. The encoder, the audio codec and the
/// container come after it (helper_args for the exact save, xport::export_args for the export).
pub fn common_args(
    prep: &Prepared,
    plan: &ExactSavePlan,
    file: &ExactFilePlan,
    input: &Path,
    filter_file: &Path,
    final_label: &str,
) -> Vec<OsString> {
    common_args_routed(
        prep,
        plan,
        file,
        input,
        filter_file,
        final_label,
        AudioRouting::PerTrack,
    )
}

/// Which audio streams the output gets (Task 016, REQ-EXP-03). The filter graph always builds `[aout<k>]` for every selected track; the routing says which of
/// them (or the mix built from them, `[amix]`) are mapped into the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioRouting {
    /// One stream per selected track (the exact save and the default export).
    PerTrack,
    /// One stream: the mix `[amix]` of the selected tracks.
    Mixed,
    /// No audio stream.
    Off,
}

/// Decoder threads of every input of an export/exact-save FFmpeg process (L-135).
pub const EXPORT_DECODER_THREADS: &str = "2";

/// [`common_args`] with an explicit audio routing.
pub fn common_args_routed(
    prep: &Prepared,
    plan: &ExactSavePlan,
    file: &ExactFilePlan,
    input: &Path,
    filter_file: &Path,
    final_label: &str,
    routing: AudioRouting,
) -> Vec<OsString> {
    let mut a: Vec<OsString> = Vec::new();
    let mut push = |x: &str| a.push(OsString::from(x));
    for x in [
        "-hide_banner",
        "-nostdin",
        "-nostats",
        "-v",
        "error",
        "-progress",
        "pipe:1",
        "-protocol_whitelist",
        "file",
        "-y",
        "-copyts",
    ] {
        push(x);
    }
    let mut inputs: Vec<OsString> = Vec::new();
    for seg in &file.segments {
        inputs.push("-ss".into());
        inputs.push(seek_seconds(seek_position(prep, seg)).into());
        // L-135 (Task 019): the decoder of EACH input defaults to one frame thread per logical CPU, each holding its own picture buffers; the encoder is the
        // limit of an export, so two threads decode 1080p60 far faster than needed. Measured on identical source/ranges/settings (the decoded pictures and the
        // output are bit-identical: threading changes memory and speed, never the result).
        inputs.push("-threads".into());
        inputs.push(EXPORT_DECODER_THREADS.into());
        inputs.push("-i".into());
        let mut p = OsString::from("file:");
        p.push(input.as_os_str());
        inputs.push(p);
    }
    a.extend(inputs);
    a.push("-/filter_complex".into());
    a.push(filter_file.as_os_str().to_os_string());
    let mut push = |x: &str| a.push(OsString::from(x));
    push("-map");
    push(&format!("[{final_label}]"));
    match routing {
        AudioRouting::PerTrack => {
            for k in 0..plan.tracks.len() {
                push("-map");
                push(&format!("[aout{k}]"));
            }
        }
        AudioRouting::Mixed => {
            push("-map");
            push("[amix]");
        }
        AudioRouting::Off => {}
    }
    push("-map_metadata");
    push("-1");
    // the stream tags the fast save copies (language, title, ...), read from the SOURCE scan, never from a file name (a mix or no audio has none)
    let tagged = if routing == AudioRouting::PerTrack {
        plan.tracks.len()
    } else {
        0
    };
    for (k, track) in plan.tracks.iter().take(tagged).enumerate() {
        if let Some(si) = prep.stream_of(&track.id)
            && let Some(sc) = prep.stream(si)
        {
            for key in player_ffmpeg::mux::COPIED_STREAM_TAGS {
                if let Some((_, v)) = sc.metadata.iter().find(|(kk, _)| kk == key)
                    && !v.is_empty()
                    && !(key == "language" && v == "und")
                {
                    let out_key = if key == "name" { "title" } else { key };
                    push(&format!("-metadata:s:a:{k}"));
                    push(&format!("{out_key}={v}"));
                }
            }
        }
    }
    let den = plan.video_base.den();
    for x in ["-fps_mode:v", "passthrough", "-enc_time_base:v"] {
        push(x);
    }
    push(&format!("1:{den}"));
    push("-video_track_timescale");
    push(&den.to_string());
    for x in ["-g", "60"] {
        push(x);
    }
    a
}

/// Everything for the helper command line of one output file. `filter_file` and `output` are paths of our own.
pub fn helper_args(
    prep: &Prepared,
    plan: &ExactSavePlan,
    file: &ExactFilePlan,
    input: &Path,
    filter_file: &Path,
    output: &Path,
    s: &ExactSettings,
) -> Result<Vec<OsString>, String> {
    let mut a = common_args(prep, plan, file, input, filter_file, "vout");
    let mut push = |x: &str| a.push(OsString::from(x));
    match s.encoder {
        ExactEncoder::Nvenc => {
            for x in [
                "-pix_fmt",
                "yuv420p",
                "-c:v",
                "h264_nvenc",
                "-preset",
                "p5",
                "-tune",
                "hq",
                "-rc",
                "vbr",
                "-profile:v",
                "high",
            ] {
                push(x);
            }
            push("-cq");
            push(&s.quality.min(51).to_string());
            push("-b:v");
            push("0");
            push("-maxrate");
            push(&format!("{}M", s.max_video_mbps));
            push("-bufsize");
            push(&format!("{}M", s.max_video_mbps.saturating_mul(2)));
        }
        ExactEncoder::MediaFoundation => {
            // MF quality 0..=100 (higher = better); the cq scale 0..=51 (lower = better) is mapped linearly
            let q = 100 - u32::from(s.quality.min(51)) * 100 / 51;
            // the Media Foundation encoder takes NV12 only (the same 8-bit 4:2:0 picture in another memory layout)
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
                push(x);
            }
            push("-quality");
            push(&q.to_string());
        }
    }
    push("-c:a");
    push("aac");
    push("-b:a");
    push(&format!("{}k", s.audio_kbps));
    push("-f");
    push(match prep.out_format {
        "matroska" => "matroska",
        _ => "mp4",
    });
    a.push(OsString::from(format!("file:{}", output.display())));
    Ok(a)
}

/// The last `n` non-empty lines of a message tail, joined (the first line of an error is often the cause, the last one only its consequence).
fn last_messages(tail: &str, n: usize) -> String {
    let lines: Vec<&str> = tail.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return "no message".into();
    }
    lines[lines.len().saturating_sub(n)..].join(" | ")
}

/// Arguments of the helper run that decodes a whole written file to nowhere (`-v error`: any message is a problem; `-progress`: the number of pictures
/// the decoder produced and the position, one block per second).
#[must_use]
pub fn decode_check_args(path: &Path) -> Vec<OsString> {
    let mut a: Vec<OsString> = Vec::new();
    for x in [
        "-hide_banner",
        "-nostdin",
        "-nostats",
        "-v",
        "error",
        "-progress",
        "pipe:1",
        "-stats_period",
        "1",
        "-protocol_whitelist",
        "file",
        "-i",
    ] {
        a.push(x.into());
    }
    let mut p = OsString::from("file:");
    p.push(path.as_os_str());
    a.push(p);
    // pass-through: no picture is repeated or dropped on the way to the null muxer, so the count is what the decoder produced
    for x in ["-map", "0", "-fps_mode:v", "passthrough", "-f", "null", "-"] {
        a.push(x.into());
    }
    a
}

/// Longest time the full decode of one written file may take before it is stopped (the file is closed and at most a few GiB; decoding is much faster than real time).
const DECODE_CHECK_LIMIT: Duration = Duration::from_secs(1800);

/// Decodes the whole CLOSED file to nowhere (frames are dropped as they come: the memory does not grow with the length of the film) and returns the number of
/// video pictures the DECODER produced (L-109: the packets of a file are not the pictures a player shows, L-108). Any decoder message, a non-zero exit code or a
/// run without the end marker is an error; `total_us` (0 = unknown) only scales the progress (`0.0..=1.0`); cancelling ends the process.
pub fn decode_count(
    tools: &HelperTools,
    path: &Path,
    total_us: f64,
    hang_timeout: Option<Duration>,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f32),
) -> Result<u64, String> {
    let mut spec = HelperSpec::new(&tools.exe, decode_check_args(path));
    spec.max_stdout_bytes = 4 * 1024 * 1024;
    spec.timeout = Some(hang_timeout.unwrap_or(DECODE_CHECK_LIMIT));
    let mut pictures: Option<u64> = None;
    let mut ended = false;
    let o = run_helper(&spec, cancel, &mut |l| {
        if let Some(v) = l.strip_prefix("frame=") {
            pictures = v.trim().parse().ok();
        } else if l.trim() == "progress=end" {
            ended = true;
        } else if let Some(f) = out_time_fraction(l, total_us) {
            progress(f);
        }
    })?;
    match o.end {
        HelperEnd::Exited(0) if o.stderr_tail.trim().is_empty() => {}
        HelperEnd::Cancelled => return Err("cancelled".into()),
        HelperEnd::Exited(0) => {
            return Err(format!(
                "the decoder reports problems in the written file: {}",
                o.stderr_tail.lines().next().unwrap_or("")
            ));
        }
        HelperEnd::TimedOut => return Err("the decode check did not finish in time".into()),
        other => return Err(format!("the decode check failed: {other:?}")),
    }
    if !ended {
        return Err("the decode check did not report its end".into());
    }
    pictures.ok_or_else(|| "the decode check reported no picture count".to_string())
}

/// MP4 only. Rewrites the CLOSED file the encoder made with a stream copy (no re-encoding; the same streams, the same times).
///
/// Why (L-108): the encoders give their packets no duration, so the muxer of the encoder run does not know how long the LAST picture lasts and writes the end of
/// the edit list (rounded to a millisecond) at the START of the last picture; a player that honours the list then never shows it (278 packets, 277 pictures
/// decoded). A stream copy reads every sample duration from the sample table, writes a complete edit list and keeps the AAC priming trimming. Options that
/// remove the edit list instead were measured to shift the audio by the AAC priming (about 21 ms) and are not used (docs/phases/LIBRARY_EDITOR_UX.md §12).
/// The rewritten file replaces `file` only when FFmpeg ended cleanly; a failure or a cancel removes the copy.
pub fn remux_mp4(
    tools: &HelperTools,
    file: &Path,
    hang_timeout: Option<Duration>,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let name = file
        .file_name()
        .ok_or("the written file has no name")?
        .to_string_lossy()
        .into_owned();
    let copy_name = match name.strip_suffix(".part") {
        Some(stem) => format!("{stem}.r.part"),
        None => format!("{name}.r.part"),
    };
    let copy = file.with_file_name(copy_name);
    let mut a: Vec<OsString> = Vec::new();
    for x in [
        "-hide_banner",
        "-nostdin",
        "-nostats",
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-y",
        "-i",
    ] {
        a.push(x.into());
    }
    let mut input = OsString::from("file:");
    input.push(file.as_os_str());
    a.push(input);
    for x in ["-map", "0", "-c", "copy", "-f", "mp4"] {
        a.push(x.into());
    }
    let mut output = OsString::from("file:");
    output.push(copy.as_os_str());
    a.push(output);
    let mut spec = HelperSpec::new(&tools.exe, a);
    spec.timeout = Some(hang_timeout.unwrap_or(DECODE_CHECK_LIMIT));
    let result = (|| {
        let o = run_helper(&spec, cancel, &mut |_| {})?;
        match o.end {
            HelperEnd::Exited(0) if o.stderr_tail.trim().is_empty() => {}
            HelperEnd::Cancelled => return Err("cancelled".to_string()),
            HelperEnd::Exited(0) => {
                return Err(format!(
                    "rewriting the MP4 file reported problems: {}",
                    o.stderr_tail.lines().next().unwrap_or("")
                ));
            }
            other => return Err(format!("rewriting the MP4 file failed: {other:?}")),
        }
        let len = std::fs::metadata(&copy).map_or(0, |m| m.len());
        if len == 0 {
            return Err("rewriting the MP4 file produced an empty file".into());
        }
        std::fs::rename(&copy, file)
            .map_err(|e| format!("cannot replace the written file with its rewritten copy: {e}"))
    })();
    if result.is_err() {
        // our own copy only (named from the temporary file of this save, same folder)
        let _ = std::fs::remove_file(&copy);
    }
    result
}

/// Upper bound of the size of one output file (for the free-space check): the rate bounds times the duration, plus container overhead.
#[must_use]
pub fn estimate_bytes(file: &ExactFilePlan, plan: &ExactSavePlan, s: &ExactSettings) -> u64 {
    let secs = file.duration.as_secs_f64().max(0.0).ceil() as u64 + 1;
    let video = u64::from(s.max_video_mbps) * 1_000_000 / 8;
    let audio = u64::from(s.audio_kbps) * 1000 / 8 * plan.tracks.len() as u64;
    (video + audio).saturating_mul(secs) * 102 / 100
}

/// The verified FFmpeg folder as a helper: the held files keep the verified bytes in place while it runs.
#[derive(Debug)]
pub struct HelperTools {
    /// Canonical folder.
    pub dir: PathBuf,
    /// `ffmpeg.exe` in it.
    pub exe: PathBuf,
    held: Vec<PinnedFile>,
}

/// One verification of the pinned FFmpeg set shared by the services of ONE editor session (Task 017-U, the ~345 MiB of reads per editor open: the thumbnail
/// and the waveform service each hashed the whole set, ~173 MiB, so the editor read it twice). The first caller verifies (the others wait for it and take
/// the same result); the verified files stay held while any clone of the cell is alive. The guarantee is the one of [`HelperTools::verify`]; nothing is
/// remembered beyond the session (a new editor session verifies again), and a failure is remembered for the session like before.
#[derive(Clone, Debug, Default)]
pub struct SharedTools {
    cell: std::sync::Arc<std::sync::Mutex<VerifiedOnce>>,
}

/// The remembered outcome of the one verification of a [`SharedTools`] cell: the folder as it was given, and the tools or the reason they cannot be used.
type VerifiedOnce = Option<(PathBuf, Result<std::sync::Arc<HelperTools>, String>)>;

impl SharedTools {
    /// The verified tools of `ffmpeg_dir`, verifying them on the first call only. A verdict is only ever reused for the SAME folder it was given for
    /// (Task 017-V): another folder is verified on its own and its result is not remembered; a folder whose files differ from the pinned set is never
    /// accepted through a verdict of another folder.
    pub fn get(&self, ffmpeg_dir: &Path) -> Result<std::sync::Arc<HelperTools>, String> {
        let mut g = self
            .cell
            .lock()
            .map_err(|_| "the tools verification lock is poisoned".to_string())?;
        match g.as_ref() {
            Some((dir, verdict)) if dir == ffmpeg_dir => return verdict.clone(),
            Some(_) => return HelperTools::verify(ffmpeg_dir).map(std::sync::Arc::new),
            None => {}
        }
        let verdict = HelperTools::verify(ffmpeg_dir).map(std::sync::Arc::new);
        *g = Some((ffmpeg_dir.to_path_buf(), verdict.clone()));
        verdict
    }

    /// Whether a verification ran through this cell (for tests and diagnostics).
    #[must_use]
    pub fn verified_once(&self) -> bool {
        self.cell.lock().map(|g| g.is_some()).unwrap_or(false)
    }
}

impl HelperTools {
    /// Verifies the whole pinned set of `ffmpeg_dir` (see [`HELPER_PINS`]) and keeps it open without write/delete sharing.
    pub fn verify(ffmpeg_dir: &Path) -> Result<Self, String> {
        let dir = canonical_dll_dir(ffmpeg_dir)?;
        let held = verify_pinned(&dir, &HELPER_PINS)?;
        let exe = held
            .iter()
            .find(|h| h.path.file_name().is_some_and(|n| n == "ffmpeg.exe"))
            .map(|h| h.path.clone())
            .ok_or("ffmpeg.exe is not in the verified set")?;
        Ok(HelperTools { dir, exe, held })
    }

    /// Number of files held.
    #[must_use]
    pub fn held_files(&self) -> usize {
        self.held.len()
    }
}

fn out_time_fraction(line: &str, total_us: f64) -> Option<f32> {
    let v = line.strip_prefix("out_time_us=")?;
    let us: f64 = v.trim().parse().ok()?;
    if total_us <= 0.0 {
        return None;
    }
    Some((us / total_us).clamp(0.0, 1.0) as f32)
}

/// The result of running the helper for one file.
#[derive(Debug, Clone)]
pub struct EncodeRun {
    /// How the helper ended.
    pub end: HelperEnd,
    /// Tail of its stderr.
    pub stderr_tail: String,
    /// Seconds it ran.
    pub seconds: f64,
    /// Process id (log only).
    pub pid: u32,
}

/// Runs the helper for one output file and writes the result to `output` (a temporary file of the save protocol).
#[allow(clippy::too_many_arguments)] // one flat call per save; a parameter struct would only rename the same inputs
pub fn encode_file(
    tools: &HelperTools,
    prep: &Prepared,
    plan: &ExactSavePlan,
    file: &ExactFilePlan,
    input: &Path,
    output: &Path,
    s: &ExactSettings,
    cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f32),
) -> Result<EncodeRun, String> {
    let graph = filter_graph(prep, plan, file)?;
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
        let args = helper_args(prep, plan, file, input, &filter_file, output, s)?;
        let mut spec = HelperSpec::new(&tools.exe, args);
        spec.timeout = s.hang_timeout;
        let total_us = file.duration.as_secs_f64() * 1_000_000.0;
        let started = std::time::Instant::now();
        let outcome = run_helper(&spec, cancel, &mut |l| {
            if let Some(f) = out_time_fraction(l, total_us) {
                progress(f);
            }
        })?;
        Ok(EncodeRun {
            end: outcome.end,
            stderr_tail: outcome.stderr_tail,
            seconds: started.elapsed().as_secs_f64(),
            pid: outcome.pid,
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

/// What the exact save wrote.
#[derive(Debug)]
pub struct ExactReport {
    /// Save outcome (published files and the error that stopped the job, if any).
    pub outcome: SaveOutcome,
    /// One entry per published file.
    pub files: Vec<ExactFileReport>,
}

/// One published file of an exact save.
#[derive(Debug, Clone)]
pub struct ExactFileReport {
    /// Final path.
    pub path: PathBuf,
    /// Encoder run.
    pub run: EncodeRunSummary,
    /// Result check.
    pub check: crate::verify_exact::ExactCheck,
}

/// Compact form of [`EncodeRun`] for reports.
#[derive(Debug, Clone)]
pub struct EncodeRunSummary {
    /// Seconds the helper ran.
    pub seconds: f64,
    /// Encoder.
    pub encoder: &'static str,
}

/// Writes `plan` as exact (re-encoded) files named `names` into `out_dir` (never overwriting; temporary file → verify → publish).
#[allow(clippy::too_many_arguments)] // one flat call per save; a parameter struct would only rename the same inputs
pub fn exact_save(
    ff: &Ffmpeg,
    tools: &HelperTools,
    opened: &Opened,
    plan: &ExactSavePlan,
    out_dir: &Path,
    names: &[String],
    s: &ExactSettings,
    cancel: &CancelToken,
    registry: Option<(&Registry, Owner)>,
    progress: &mut dyn FnMut(Progress),
) -> Result<ExactReport, String> {
    planned_format(&opened.prepared, plan, s).map_err(|e| e.to_string())?;
    let estimates: Vec<u64> = plan
        .files
        .iter()
        .map(|f| estimate_bytes(f, plan, s))
        .collect();
    let runs: std::cell::RefCell<Vec<Option<EncodeRun>>> =
        std::cell::RefCell::new(vec![None; plan.files.len()]);
    let checks: std::cell::RefCell<Vec<Option<crate::verify_exact::ExactCheck>>> =
        std::cell::RefCell::new(vec![None; plan.files.len()]);
    let sj = SaveJob {
        guard: &opened.guard,
        dir: out_dir,
        names,
        estimated_bytes: &estimates,
        cancel,
        registry,
    };
    let input = opened.guard.path().to_path_buf();
    let outcome = run_save(
        &sj,
        &|d| disk::free_bytes(d),
        &mut |i, tmp, c, prog| {
            let run = encode_file(
                tools,
                &opened.prepared,
                plan,
                &plan.files[i],
                &input,
                tmp,
                s,
                &|| c.is_cancelled(),
                prog,
            )?;
            let res = match run.end {
                HelperEnd::Exited(0) if opened.prepared.out_format != "matroska" => {
                    remux_mp4(tools, tmp, s.hang_timeout, &|| c.is_cancelled())
                }
                HelperEnd::Exited(0) => Ok(()),
                HelperEnd::Cancelled => Err("cancelled".to_string()),
                HelperEnd::TimedOut => {
                    Err("the encoder did not finish in time and was stopped".into())
                }
                HelperEnd::OutputLimit => {
                    Err("the encoder produced too much output and was stopped".into())
                }
                HelperEnd::Exited(code) => Err(format!(
                    "the encoder stopped with code {code}: {}",
                    last_messages(&run.stderr_tail, 3)
                )),
            };
            runs.borrow_mut()[i] = Some(run);
            res
        },
        &mut |i, tmp| {
            let check = crate::verify_exact::verify_exact_output(
                ff,
                tools,
                tmp,
                &opened.prepared,
                plan,
                &plan.files[i],
                &|| cancel.is_cancelled(),
            )?;
            checks.borrow_mut()[i] = Some(check);
            Ok(())
        },
        progress,
    );
    let runs = runs.into_inner();
    let checks = checks.into_inner();
    let mut files = Vec::new();
    for (i, p) in outcome.published.iter().enumerate() {
        if let (Some(Some(r)), Some(Some(c))) = (runs.get(i), checks.get(i)) {
            files.push(ExactFileReport {
                path: p.clone(),
                run: EncodeRunSummary {
                    seconds: r.seconds,
                    encoder: s.encoder.ffmpeg_name(),
                },
                check: c.clone(),
            });
        }
    }
    Ok(ExactReport { outcome, files })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_tools_verify_once_per_cell_and_a_failure_is_remembered() {
        let cell = SharedTools::default();
        assert!(!cell.verified_once());
        let missing = std::env::temp_dir().join("mf-no-such-ffmpeg-dir-017u");
        let a = cell.get(&missing);
        assert!(a.is_err());
        assert!(cell.verified_once());
        // a clone is the same cell: the same folder is not verified again within the session, the failure is remembered
        let b = cell.clone().get(&missing);
        assert_eq!(a.unwrap_err(), b.unwrap_err());
        // another folder never inherits the verdict of the first one (Task 017-V): it is verified on its own (and fails here: it is not the pinned set)
        assert!(cell.clone().get(Path::new(".")).is_err());
        // a new session (a new cell) verifies again
        assert!(!SharedTools::default().verified_once());
    }

    /// The pinned FFmpeg set of this checkout, if present (tests that need it are `#[ignore]`d and run explicitly).
    fn pinned_ffmpeg_dir() -> Option<PathBuf> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/ffmpeg-lgpl");
        fn find(d: &Path) -> Option<PathBuf> {
            for e in std::fs::read_dir(d).ok()?.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p.join("avcodec-62.dll").exists() && p.join("ffmpeg.exe").exists() {
                        return Some(p);
                    }
                    if let Some(f) = find(&p) {
                        return Some(f);
                    }
                }
            }
            None
        }
        find(&root)
    }

    /// Task 017-V: sharing one verification between services must not weaken the identity check. With the REAL pinned set: the genuine folder is
    /// accepted and its files are held (no write sharing); a copy with ONE changed byte in a library is refused by every service of the session, and a
    /// refusal is not turned into acceptance by a clone of the cell or by a later call.
    #[test]
    #[ignore = "needs the pinned FFmpeg set in tools/ffmpeg-lgpl (copies about 170 MiB to the temp folder)"]
    fn shared_tools_still_refuse_a_changed_library_and_hold_the_verified_files() {
        let Some(good) = pinned_ffmpeg_dir() else {
            println!("SHAREDTOOLS|NOT RUN|the pinned FFmpeg set is not in tools/ffmpeg-lgpl");
            return;
        };
        // genuine set: accepted by the first caller, the same Arc for the second, files held against writing
        let cell = SharedTools::default();
        let a = cell.get(&good).expect("the pinned set must verify");
        let b = cell.clone().get(&good).expect("second service");
        assert!(
            std::sync::Arc::ptr_eq(&a, &b),
            "one verification, one result"
        );
        assert!(a.held_files() >= 8);
        let dll = good.join("avcodec-62.dll");
        assert!(
            std::fs::OpenOptions::new().write(true).open(&dll).is_err(),
            "a verified library must not be openable for writing while the tools are alive"
        );
        // tampered copy
        let bad =
            std::env::temp_dir().join(format!("mf-sharedtools-tamper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&bad);
        std::fs::create_dir_all(&bad).unwrap();
        for e in std::fs::read_dir(&good).unwrap().flatten() {
            if e.path().is_file() {
                std::fs::copy(e.path(), bad.join(e.file_name())).unwrap();
            }
        }
        let victim = bad.join("avcodec-62.dll");
        let mut bytes = std::fs::read(&victim).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0x01;
        std::fs::write(&victim, &bytes).unwrap();
        let tampered = SharedTools::default();
        let first = tampered.get(&bad);
        let second = tampered.clone().get(&bad); // the other service of the session
        assert!(first.is_err(), "a changed library must be refused");
        assert!(second.is_err(), "the other service must be refused as well");
        // a verdict for the tampered folder is not a licence for another folder, and the genuine verdict is not a licence for the tampered one
        assert!(
            cell.clone().get(&bad).is_err(),
            "the verdict of the genuine folder must not be reused for a changed copy"
        );
        drop((a, b));
        let _ = std::fs::remove_dir_all(&bad);
    }

    /// Task 024: the audio cut of a Matroska source (millisecond time base) must not be read as samples.
    #[test]
    fn the_audio_cut_of_a_millisecond_time_base_is_stated_in_seconds_and_a_sample_base_is_unchanged()
     {
        let ms = TimeBase::new(1, 1000).unwrap();
        let g = audio_cut(
            ms,
            Time::from_millis(2033),
            Time::from_millis(6033),
            Time::from_millis(4000),
            "",
        )
        .unwrap();
        assert!(
            g.starts_with("atrim=start=2.033000000:end=6.033000000,asetpts=PTS-2.033000000/TB,"),
            "{g}"
        );
        assert!(
            g.contains("apad,atrim=end=4.000000000,asetpts=N/SR/TB"),
            "{g}"
        );
        assert!(
            !g.contains("start_pts"),
            "no tick numbers of the wrong base: {g}"
        );
        let sr = TimeBase::new(1, 48_000).unwrap();
        let g = audio_cut(
            sr,
            Time::from_millis(2000),
            Time::from_millis(6000),
            Time::from_millis(4000),
            ",volume=0.500000",
        )
        .unwrap();
        assert_eq!(
            g,
            "atrim=start_pts=96000:end_pts=288000,asetpts=PTS-96000,aresample=async=1:first_pts=0,apad,atrim=end_pts=192000,volume=0.500000,asetpts=N/SR/TB"
        );
    }
    #[test]
    fn the_decode_check_counts_pictures_without_changing_them() {
        // Task 017-S (L-109): the check reports the number of pictures the DECODER produced; no picture may be repeated or dropped on the way to the null muxer
        let a: Vec<String> = decode_check_args(Path::new("x.mp4"))
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let has = |w: &[&str]| a.windows(w.len()).any(|x| x == w);
        assert!(has(&["-v", "error"]), "any decoder message is an error");
        assert!(
            has(&["-progress", "pipe:1"]),
            "the picture count is read from the progress report"
        );
        assert!(
            has(&["-fps_mode:v", "passthrough"]),
            "no picture is duplicated or dropped"
        );
        assert!(
            has(&["-map", "0", "-fps_mode:v", "passthrough", "-f", "null", "-"]),
            "every stream is decoded"
        );
        assert!(
            !a.iter().any(|s| s == "-frames" || s == "-t" || s == "-ss"),
            "the whole file is decoded, not a sample"
        );
    }

    #[test]
    fn seek_text_is_rounded_down_to_microseconds() {
        assert_eq!(seek_seconds(Time::new(1, 3).unwrap()), "0.333333");
        assert_eq!(seek_seconds(Time::from_secs(5)), "5.000000");
        assert_eq!(seek_seconds(Time::from_millis(-5)), "0.000000");
    }

    #[test]
    fn progress_lines_are_parsed_and_bounded() {
        assert_eq!(
            out_time_fraction("out_time_us=500000", 1_000_000.0),
            Some(0.5)
        );
        assert_eq!(
            out_time_fraction("out_time_us=9000000", 1_000_000.0),
            Some(1.0)
        );
        assert_eq!(out_time_fraction("frame=3", 1_000_000.0), None);
        assert_eq!(out_time_fraction("out_time_us=N/A", 1_000_000.0), None);
        assert_eq!(out_time_fraction("out_time_us=5", 0.0), None);
    }

    #[test]
    fn the_helper_pin_set_matches_the_loader_pins_for_shared_files() {
        for (name, hash) in player_ffmpeg::ffi::PINNED_DLLS {
            let h = HELPER_PINS.iter().find(|(n, _)| *n == name);
            assert_eq!(h.map(|x| x.1), Some(hash), "{name}");
        }
    }
}
