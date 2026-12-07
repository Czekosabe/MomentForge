//! `mf-smartrender` — EXPERIMENTAL smart-render command (Task 021, D-120). Not part of the application, not offered in any UI, off by default.
//!
//! Copies whole closed GOPs of an H.264 MP4 and re-encodes only the frames at the edges of each range (NVENC, the source's profile/level/B-frame setting), then
//! verifies the result and publishes it ONLY into an explicitly named experimental folder, ONLY when the verification passed. The source is opened read-only; an
//! existing file is never overwritten; a failure, refusal or cancellation leaves no output and no temporary file behind.
//!
//! Usage: `mf-smartrender --ffmpeg-dir D --src FILE --ranges a-b,c-d --experimental-dir E [--cq 14] [--cancel-after-s N] [--plan-only]`
//! (`a`, `b` in milliseconds of the container timeline, `[a, b)`; the folder name must contain `smart-experimental`).
//! Exit codes: 0 published (or plan printed), 1 error, 2 refused (source class / parameter sets), 3 cancelled, 4 verification failed (nothing published).
//!
//! The in-process verification is deliberately small (clean decode, frame count, regular time grid, audio tracks kept, parameter sets measured and equal);
//! the independent check is `scripts/task021-verify.py`. External process: the pinned LGPL `ffmpeg`/`ffprobe` of `tools/ffmpeg-lgpl` (lab tool, see ADR 0033).

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use edit_core::gop::{AccessProof, prove_access_points, scan_access_points};
use edit_core::index::{PacketEntry, VideoIndex};
use edit_core::smart::{Segment, SegmentKind, SmartPlan, SourceClass, plan_range, refusal_reasons};
use edit_core::time::{Time, TimeBase};

/// Decoder-critical SPS fields compared between the source and a re-encoded edge (same list as the laboratory).
const CRITICAL: [&str; 18] = [
    "profile_idc",
    "level_idc",
    "chroma_format_idc",
    "bit_depth_luma_minus8",
    "log2_max_frame_num_minus4",
    "pic_order_cnt_type",
    "log2_max_pic_order_cnt_lsb_minus4",
    "max_num_ref_frames",
    "pic_width_in_mbs_minus1",
    "pic_height_in_map_units_minus1",
    "frame_mbs_only_flag",
    "direct_8x8_inference_flag",
    "frame_cropping_flag",
    "frame_crop_bottom_offset",
    "video_full_range_flag",
    "colour_primaries",
    "transfer_characteristics",
    "matrix_coefficients",
];

enum Fail {
    Error(String),
    Refused(String),
    Cancelled,
    Verification(String),
}

type R<T> = Result<T, Fail>;

fn err<T>(m: impl Into<String>) -> R<T> {
    Err(Fail::Error(m.into()))
}

struct Ctx {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    started: Instant,
    cancel_after: Option<f64>,
}

impl Ctx {
    fn check_cancel(&self) -> R<()> {
        match self.cancel_after {
            Some(s) if self.started.elapsed().as_secs_f64() > s => Err(Fail::Cancelled),
            _ => Ok(()),
        }
    }

    fn run(&self, exe: &Path, args: &[String]) -> R<(Vec<u8>, String)> {
        let out = Command::new(exe)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| Fail::Error(format!("cannot start {}: {e}", exe.display())))?;
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        if !out.status.success() {
            let tail: String = stderr
                .chars()
                .rev()
                .take(300)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            return err(format!("{} failed ({}): {tail}", exe.display(), out.status));
        }
        Ok((out.stdout, stderr))
    }

    fn ff(&self, args: &[&str]) -> R<(Vec<u8>, String)> {
        let v: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        self.run(&self.ffmpeg, &v)
    }

    fn probe(&self, args: &[&str]) -> R<String> {
        let v: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        Ok(String::from_utf8_lossy(&self.run(&self.ffprobe, &v)?.0).into_owned())
    }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// `streams.stream.N.key="value"` lines of `ffprobe -of flat` -> per stream map.
fn flat_streams(text: &str) -> BTreeMap<usize, BTreeMap<String, String>> {
    let mut m: BTreeMap<usize, BTreeMap<String, String>> = BTreeMap::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("streams.stream.") else {
            continue;
        };
        let Some((idx, kv)) = rest.split_once('.') else {
            continue;
        };
        let Some((k, v)) = kv.split_once('=') else {
            continue;
        };
        if let Ok(i) = idx.parse::<usize>() {
            m.entry(i)
                .or_default()
                .insert(k.to_string(), v.trim_matches('"').to_string());
        }
    }
    m
}

fn parse_ranges(s: &str) -> R<Vec<(i64, i64)>> {
    let mut out = Vec::new();
    for part in s.split(',') {
        let (a, b) = part
            .split_once('-')
            .ok_or_else(|| Fail::Error(format!("bad range '{part}'")))?;
        let (a, b) = (a.trim().parse::<i64>(), b.trim().parse::<i64>());
        match (a, b) {
            (Ok(a), Ok(b)) if a >= 0 && b > a => out.push((a, b)),
            _ => return err(format!("bad range '{part}'")),
        }
    }
    if out.windows(2).any(|w| w[1].0 < w[0].1) {
        return err("ranges must be ascending and must not overlap");
    }
    Ok(out)
}

fn ms_time(ms: i64) -> R<Time> {
    Time::new(i128::from(ms), 1000).map_err(|e| Fail::Error(format!("{e}")))
}

fn video_index(ctx: &Ctx, src: &str, base: TimeBase) -> R<VideoIndex> {
    let text = ctx.probe(&[
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "packet=pts,dts,duration,flags",
        "-of",
        "csv=p=0",
        src,
    ])?;
    let mut packets = Vec::new();
    for l in text.lines() {
        let f: Vec<&str> = l.trim().split(',').collect();
        if f.len() < 4 {
            continue;
        }
        let n = |s: &str| s.parse::<i64>().ok();
        packets.push(PacketEntry {
            pts: n(f[0]),
            dts: n(f[1]),
            duration: n(f[2]).unwrap_or(0),
            key: f[3].contains('K'),
        });
    }
    VideoIndex::new(base, packets).map_err(|e| Fail::Error(format!("video index: {e}")))
}

/// Distinct SPS / PPS NAL units of the stream (every one that occurs), read as a stream with a bounded buffer.
fn parameter_sets(ctx: &Ctx, path: &str) -> R<(usize, usize)> {
    let mut child = Command::new(&ctx.ffmpeg)
        .args([
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-i",
            path,
            "-map",
            "0:v:0",
            "-c",
            "copy",
            "-bsf:v",
            "h264_mp4toannexb",
            "-f",
            "h264",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Fail::Error(format!("cannot start ffmpeg: {e}")))?;
    let mut out = child
        .stdout
        .take()
        .ok_or_else(|| Fail::Error("no pipe".into()))?;
    let (mut sps, mut pps): (Vec<Vec<u8>>, Vec<Vec<u8>>) = (Vec::new(), Vec::new());
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 1 << 20];
    let flush = |nal: &[u8], sps: &mut Vec<Vec<u8>>, pps: &mut Vec<Vec<u8>>| {
        let trimmed_len = nal.iter().rposition(|&b| b != 0).map_or(0, |p| p + 1);
        let nal = &nal[..trimmed_len];
        match nal.first().map(|b| b & 0x1F) {
            Some(7) if !sps.iter().any(|x| x == nal) => sps.push(nal.to_vec()),
            Some(8) if !pps.iter().any(|x| x == nal) => pps.push(nal.to_vec()),
            _ => {}
        }
    };
    loop {
        let n = out
            .read(&mut chunk)
            .map_err(|e| Fail::Error(format!("read: {e}")))?;
        if n == 0 {
            break;
        }
        pending.extend_from_slice(&chunk[..n]);
        // split at every start code except the last one (it may continue in the next chunk)
        let mut starts = Vec::new();
        let mut i = 0;
        while i + 3 <= pending.len() {
            if pending[i] == 0 && pending[i + 1] == 0 && pending[i + 2] == 1 {
                starts.push(i);
                i += 3;
            } else {
                i += 1;
            }
        }
        if starts.len() >= 2 {
            for w in starts.windows(2) {
                flush(&pending[w[0] + 3..w[1]], &mut sps, &mut pps);
            }
            let keep_from = starts[starts.len() - 1];
            pending.drain(..keep_from);
        }
        if pending.len() > (64 << 20) {
            return err("a NAL unit is larger than 64 MiB: not a stream this module understands");
        }
    }
    if pending.len() > 3 {
        flush(&pending[3..], &mut sps, &mut pps);
    }
    let status = child
        .wait()
        .map_err(|e| Fail::Error(format!("ffmpeg: {e}")))?;
    if !status.success() {
        // a partial read must never become a statement about the whole stream
        return err(format!(
            "ffmpeg could not read the whole video stream of {path} ({status})"
        ));
    }
    Ok((sps.len(), pps.len()))
}

/// First SPS of `path` as `name -> value` from ffmpeg's `trace_headers` (read only).
fn sps_fields(ctx: &Ctx, path: &str) -> R<BTreeMap<String, i64>> {
    let (_, e) = ctx.ff(&[
        "-hide_banner",
        "-nostdin",
        "-i",
        path,
        "-map",
        "0:v:0",
        "-c",
        "copy",
        "-bsf:v",
        "trace_headers",
        "-t",
        "0.5",
        "-f",
        "null",
        "-",
    ])?;
    let mut vals = BTreeMap::new();
    let mut in_sps = false;
    for line in e.lines() {
        if line.contains("Sequence Parameter Set") {
            if !vals.is_empty() {
                break;
            }
            in_sps = true;
            continue;
        }
        if line.contains("Picture Parameter Set") && !vals.is_empty() {
            break;
        }
        if !in_sps {
            continue;
        }
        let Some((left, right)) = line.rsplit_once(" = ") else {
            continue;
        };
        let toks: Vec<&str> = left.split_whitespace().collect();
        // "[trace_headers @ 0x..] <bit position> <name> <bits>"
        if toks.len() < 3 {
            continue;
        }
        let name = toks[toks.len() - 2];
        if CRITICAL.contains(&name)
            && let Ok(v) = right.trim().parse::<i64>()
        {
            vals.entry(name.to_string()).or_insert(v);
        }
    }
    Ok(vals)
}

fn level_max_kbps(level: u32) -> Option<u32> {
    Some(match level {
        30 => 10_000,
        31 => 14_000,
        32 | 40 => 20_000,
        41 | 42 => 50_000,
        50 => 135_000,
        51 | 52 => 240_000,
        _ => return None,
    })
}

fn encode_args(profile: &str, level: u32, b_frames: bool, cq: u32) -> Vec<String> {
    let prof = match profile {
        "Constrained Baseline" | "Baseline" => "baseline",
        "Main" => "main",
        _ => "high",
    };
    let (rate, buf) = match level_max_kbps(level) {
        None => ("100M".to_string(), "200M".to_string()),
        Some(k) => {
            let f = if prof == "high" { 1.25 } else { 1.0 };
            (
                format!("{}k", (f64::from(k) * f) as u32),
                format!("{}k", (2.0 * f64::from(k) * f) as u32),
            )
        }
    };
    let mut a: Vec<String> = [
        "-c:v",
        "h264_nvenc",
        "-preset",
        "p5",
        "-tune",
        "hq",
        "-rc",
        "vbr",
        "-cq",
    ]
    .iter()
    .map(|s| (*s).into())
    .collect();
    a.extend([
        cq.to_string(),
        "-b:v".into(),
        "0".into(),
        "-maxrate".into(),
        rate,
        "-bufsize".into(),
        buf,
        "-profile:v".into(),
        prof.into(),
        "-bf".into(),
        if b_frames { "2".into() } else { "0".into() },
    ]);
    a.extend(
        [
            "-g",
            "1000",
            "-forced-idr",
            "1",
            "-pix_fmt",
            "yuv420p",
            "-fps_mode",
            "passthrough",
        ]
        .iter()
        .map(|s| (*s).to_string()),
    );
    if level > 0 {
        a.extend(["-level".into(), format!("{}.{}", level / 10, level % 10)]);
    }
    a
}

fn seconds(video: &VideoIndex, rank: usize) -> f64 {
    video.frame_by_rank(rank).map_or_else(
        || video.end_time().as_secs_f64(),
        |f| video.pts_time(f.decode_index).as_secs_f64(),
    )
}

struct Opts {
    src: String,
    ranges: Vec<(i64, i64)>,
    exp_dir: PathBuf,
    cq: u32,
    plan_only: bool,
}

fn now_id() -> String {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{:x}-{:x}", n, std::process::id())
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

struct Done {
    out: PathBuf,
    report: String,
}

fn execute(ctx: &Ctx, o: &Opts) -> R<Done> {
    if !o
        .exp_dir
        .file_name()
        .is_some_and(|n| n.to_string_lossy().contains("smart-experimental"))
    {
        return err(
            "the output folder must be named explicitly and contain 'smart-experimental' (nothing is ever published into a normal library folder)",
        );
    }
    fs::create_dir_all(&o.exp_dir).map_err(|e| Fail::Error(format!("experimental folder: {e}")))?;
    // absolute paths everywhere below: the concat list and the child processes must not depend on the working folder
    let exp_dir = std::path::absolute(&o.exp_dir)
        .map_err(|e| Fail::Error(format!("experimental folder: {e}")))?;
    let src = o.src.as_str();
    let mut stages: Vec<(&str, f64)> = Vec::new();
    let t0 = Instant::now();
    // --- scan -------------------------------------------------------------------------------------------------------------------------------------
    let streams =
        flat_streams(&ctx.probe(&["-v", "error", "-show_streams", "-of", "flat", src])?);
    let fmt = ctx.probe(&[
        "-v",
        "error",
        "-show_entries",
        "format=format_name",
        "-of",
        "default=nw=1:nk=1",
        src,
    ])?;
    let vs = streams
        .iter()
        .find(|(_, m)| m.get("codec_type").map(String::as_str) == Some("video"))
        .map(|(i, m)| (*i, m))
        .ok_or_else(|| Fail::Error("no video stream".into()))?;
    let v = vs.1;
    let tb = v
        .get("time_base")
        .and_then(|t| t.split_once('/'))
        .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
        .ok_or_else(|| Fail::Error("time base".into()))?;
    let base = TimeBase::new(tb.0, tb.1).map_err(|e| Fail::Error(format!("{e}")))?;
    let mut video = video_index(ctx, src, base)?;
    let access = scan_access_points(Path::new(src), &AtomicBool::new(false));
    let proven = matches!(
        prove_access_points(Path::new(src), &AtomicBool::new(false)),
        AccessProof::ClosedIdr { .. }
    );
    if let Ok(map) = &access
        && map.samples as usize == video.len()
    {
        video.retain_clean_starts(|i| !map.is_unsafe(i));
    }
    let (n_sps, n_pps) = parameter_sets(ctx, src)?;
    let fps_ok = {
        let mut pts: Vec<i64> = (0..video.len()).map(|i| video.pts(i)).collect();
        pts.sort_unstable();
        pts.windows(2)
            .map(|w| w[1] - w[0])
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            <= 1
    };
    let audio: Vec<&BTreeMap<String, String>> = streams
        .values()
        .filter(|m| m.get("codec_type").map(String::as_str) == Some("audio"))
        .collect();
    let class = SourceClass {
        mp4: fmt.contains("mp4") || fmt.contains("mov"),
        h264: v.get("codec_name").map(String::as_str) == Some("h264"),
        yuv420p_8bit: v.get("pix_fmt").map(String::as_str) == Some("yuv420p"),
        cfr: fps_ok,
        sdr: !matches!(
            v.get("color_transfer").map(String::as_str),
            Some("smpte2084" | "arib-std-b67")
        ),
        closed_gop_proven: proven,
        single_parameter_set: n_sps == 1 && n_pps == 1,
        audio_tracks: audio.len(),
        all_audio_aac: audio
            .iter()
            .all(|m| m.get("codec_name").map(String::as_str) == Some("aac")),
    };
    // `-ss` is relative to the container start time; the planner works on absolute presentation times, so a source that does not start at 0 is refused
    // (review finding, Task 021) instead of being cut at shifted positions
    let container_start = ctx.probe(&[
        "-v",
        "error",
        "-show_entries",
        "format=start_time",
        "-of",
        "default=nw=1:nk=1",
        src,
    ])?;
    let starts_at_zero = container_start
        .trim()
        .parse::<f64>()
        .is_ok_and(|t| t.abs() < 1e-6);
    let mut reasons = refusal_reasons(&class);
    if !starts_at_zero {
        reasons.push("the container start time is not 0 (`-ss` offsets are not supported)");
    }
    if !reasons.is_empty() {
        return Err(Fail::Refused(reasons.join("; ")));
    }
    stages.push(("scan", t0.elapsed().as_secs_f64()));
    // --- plan -------------------------------------------------------------------------------------------------------------------------------------
    let mut segs: Vec<Segment> = Vec::new();
    let mut plans: Vec<SmartPlan> = Vec::new();
    for &(a, b) in &o.ranges {
        let p = plan_range(&video, ms_time(a)?, ms_time(b)?)
            .map_err(|e| Fail::Error(format!("{e:?}")))?;
        segs.extend(p.segments.iter().copied());
        plans.push(p);
    }
    let copied: usize = plans.iter().map(SmartPlan::copied).sum();
    let encoded: usize = plans.iter().map(SmartPlan::encoded).sum();
    let total_frames = copied + encoded;
    let fps = v
        .get("avg_frame_rate")
        .and_then(|s| s.split_once('/'))
        .and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?))
        .filter(|f| *f > 0.0)
        .ok_or_else(|| Fail::Error("frame rate".into()))?;
    let dt = 1.0 / fps;
    if o.plan_only {
        let rows: Vec<String> = segs
            .iter()
            .map(|s| {
                format!(
                    "{{\"kind\":\"{:?}\",\"frames\":{},\"why\":\"{}\"}}",
                    s.kind,
                    s.frames(),
                    s.why
                )
            })
            .collect();
        return Ok(Done {
            out: PathBuf::new(),
            report: format!(
                "{{\"plan_only\":true,\"frames_copied\":{copied},\"frames_encoded\":{encoded},\"segments\":[{}]}}",
                rows.join(",")
            ),
        });
    }
    // --- work -------------------------------------------------------------------------------------------------------------------------------------
    let id = now_id();
    let work = exp_dir.join(format!(".work-{id}"));
    fs::create_dir_all(&work).map_err(|e| Fail::Error(format!("work folder: {e}")))?;
    let guard = WorkGuard {
        dir: work.clone(),
        root: exp_dir.clone(),
    };
    let partial = exp_dir.join(format!(".partial-{id}.mp4"));
    let _partial_guard = FileGuard(partial.clone());
    let profile = v.get("profile").cloned().unwrap_or_default();
    let level: u32 = v.get("level").and_then(|l| l.parse().ok()).unwrap_or(0);
    let b_frames = v
        .get("has_b_frames")
        .and_then(|b| b.parse::<u32>().ok())
        .unwrap_or(0)
        > 0;
    let enc = encode_args(&profile, level, b_frames, o.cq);
    let (mut t_enc, mut t_copy) = (0.0, 0.0);
    let mut parts: Vec<(PathBuf, usize)> = Vec::new();
    let mut first_encoded: Option<PathBuf> = None;
    for (i, s) in segs.iter().enumerate() {
        ctx.check_cancel()?;
        let part = work.join(format!("seg{i:02}.ts"));
        let t = Instant::now();
        let pts = seconds(&video, s.first_rank);
        let ss = if s.kind == SegmentKind::Encode {
            pts - 0.25 * dt
        } else {
            pts + 0.0005
        };
        let mut a: Vec<String> = ["-hide_banner", "-v", "error", "-y", "-ss"]
            .iter()
            .map(|x| (*x).to_string())
            .collect();
        a.extend([
            format!("{ss:.6}"),
            "-i".into(),
            src.into(),
            "-map".into(),
            "0:v:0".into(),
            "-an".into(),
            "-frames:v".into(),
            s.frames().to_string(),
        ]);
        if s.kind == SegmentKind::Encode {
            a.extend(enc.iter().cloned());
        } else {
            a.extend(["-c".into(), "copy".into()]);
        }
        a.extend([
            "-f".into(),
            "mpegts".into(),
            part.to_string_lossy().into_owned(),
        ]);
        ctx.run(&ctx.ffmpeg, &a)?;
        let d = t.elapsed().as_secs_f64();
        if s.kind == SegmentKind::Encode {
            t_enc += d;
            first_encoded.get_or_insert(part.clone());
        } else {
            t_copy += d;
        }
        parts.push((part, s.frames()));
    }
    stages.push(("encode_edges", t_enc));
    stages.push(("copy_interior", t_copy));
    // --- parameter compatibility (never rewritten; nothing measured = refusal) ----------------------------------------------------------------------
    let t = Instant::now();
    if copied > 0
        && let Some(edge) = &first_encoded
    {
        let (a, b) = (
            sps_fields(ctx, src)?,
            sps_fields(ctx, &edge.to_string_lossy())?,
        );
        if a.is_empty() || b.is_empty() {
            return Err(Fail::Refused("the decoder-critical SPS fields could not be measured on the source or on a re-encoded edge".into()));
        }
        let diffs: Vec<String> = CRITICAL
            .iter()
            .filter(|k| a.get(**k) != b.get(**k))
            .map(|k| format!("{k}: {:?} -> {:?}", a.get(*k), b.get(*k)))
            .collect();
        if !diffs.is_empty() {
            return Err(Fail::Refused(format!(
                "the re-encoded segments differ from the copied source in decoder-critical SPS fields: {}",
                diffs.join(", ")
            )));
        }
    }
    stages.push(("compat_check", t.elapsed().as_secs_f64()));
    // --- audio: ONE encode of the concatenated spans per track ------------------------------------------------------------------------------------------
    let t = Instant::now();
    let mut audio_args: Vec<String> = Vec::new();
    let audio_out = work.join("audio.mp4");
    if !audio.is_empty() {
        ctx.check_cancel()?;
        let mut spans: Vec<(f64, f64)> = Vec::new();
        for &(a, b) in &o.ranges {
            let fa = video
                .first_at_or_after(ms_time(a)?)
                .map_or(video.len(), |f| f.rank);
            let fb = video
                .first_at_or_after(ms_time(b)?)
                .map_or(video.len(), |f| f.rank);
            spans.push((seconds(&video, fa), seconds(&video, fb)));
        }
        let mut filt: Vec<String> = Vec::new();
        for k in 0..audio.len() {
            for (j, (sa, sb)) in spans.iter().enumerate() {
                filt.push(format!(
                    "[0:a:{k}]atrim=start={sa:.6}:end={sb:.6},asetpts=PTS-STARTPTS[t{k}_{j}]"
                ));
            }
            let ins: String = (0..spans.len()).map(|j| format!("[t{k}_{j}]")).collect();
            filt.push(format!("{ins}concat=n={}:v=0:a=1[a{k}]", spans.len()));
        }
        let mut a: Vec<String> = [
            "-hide_banner",
            "-v",
            "error",
            "-y",
            "-i",
            src,
            "-filter_complex",
        ]
        .iter()
        .map(|x| (*x).to_string())
        .collect();
        a.push(filt.join(";"));
        for (k, m) in audio.iter().enumerate() {
            let br = m
                .get("bit_rate")
                .and_then(|b| b.parse::<u32>().ok())
                .unwrap_or(160_000)
                .clamp(96_000, 320_000);
            a.extend([
                "-map".into(),
                format!("[a{k}]"),
                format!("-c:a:{k}"),
                "aac".into(),
                format!("-b:a:{k}"),
                br.to_string(),
            ]);
        }
        a.extend([
            "-ar".into(),
            "48000".into(),
            audio_out.to_string_lossy().into_owned(),
        ]);
        ctx.run(&ctx.ffmpeg, &a)?;
        audio_args = vec![
            "-i".into(),
            audio_out.to_string_lossy().into_owned(),
            "-map".into(),
            "1:a".into(),
        ];
    }
    stages.push(("audio_encode", t.elapsed().as_secs_f64()));
    // --- join + mux (every part's exact length is stated: frames / fps) ---------------------------------------------------------------------------------
    ctx.check_cancel()?;
    let t = Instant::now();
    let list = work.join("list.txt");
    let mut text = String::new();
    for (p, frames) in &parts {
        text.push_str(&format!(
            "file '{}'\nduration {:.9}\n",
            p.to_string_lossy()
                .replace('\\', "/")
                .replace('\'', "'\\''"),
            *frames as f64 / fps
        ));
    }
    fs::write(&list, text).map_err(|e| Fail::Error(format!("list: {e}")))?;
    let mut a: Vec<String> = [
        "-hide_banner",
        "-v",
        "error",
        "-y",
        "-f",
        "concat",
        "-safe",
        "0",
        "-i",
    ]
    .iter()
    .map(|x| (*x).to_string())
    .collect();
    a.push(list.to_string_lossy().into_owned());
    a.extend(audio_args);
    a.extend(
        [
            "-map",
            "0:v:0",
            "-c",
            "copy",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ]
        .iter()
        .map(|x| (*x).to_string()),
    );
    a.push(partial.to_string_lossy().into_owned());
    ctx.run(&ctx.ffmpeg, &a)?;
    stages.push(("join_mux", t.elapsed().as_secs_f64()));
    // --- in-process verification (the independent check is scripts/task021-verify.py) -------------------------------------------------------------------------
    ctx.check_cancel()?;
    let t = Instant::now();
    let p = partial.to_string_lossy().into_owned();
    let (_, dec_err) = ctx.ff(&[
        "-hide_banner",
        "-v",
        "error",
        "-nostdin",
        "-i",
        &p,
        "-f",
        "null",
        "-",
    ])?;
    if !dec_err.trim().is_empty() {
        return Err(Fail::Verification(format!(
            "the result does not decode cleanly: {}",
            dec_err.trim().chars().take(200).collect::<String>()
        )));
    }
    let rs = flat_streams(&ctx.probe(&["-v", "error", "-show_streams", "-of", "flat", &p])?);
    if rs
        .values()
        .filter(|m| m.get("codec_type").map(String::as_str) == Some("audio"))
        .count()
        != audio.len()
    {
        return Err(Fail::Verification("an audio track was lost".into()));
    }
    let times = ctx.probe(&[
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "packet=pts_time",
        "-of",
        "csv=p=0",
        &p,
    ])?;
    let mut pt: Vec<f64> = times
        .lines()
        .filter_map(|l| l.trim().trim_end_matches(',').parse().ok())
        .collect();
    pt.sort_by(f64::total_cmp);
    if pt.len() != total_frames {
        return Err(Fail::Verification(format!(
            "frame count {} differs from the plan {}",
            pt.len(),
            total_frames
        )));
    }
    if pt.windows(2).any(|w| ((w[1] - w[0]) - dt).abs() > 2e-6) {
        return Err(Fail::Verification(
            "the presentation time grid is not regular".into(),
        ));
    }
    let (rs_sps, rs_pps) = parameter_sets(ctx, &p)?;
    if rs_sps == 0 || rs_pps == 0 {
        return Err(Fail::Verification(
            "no parameter sets found in the result".into(),
        ));
    }
    stages.push(("verify_in_process", t.elapsed().as_secs_f64()));
    // --- publish: reserve the final name atomically (never overwrite), then move the verified file over the reservation -----------------------------------
    let stem = Path::new(src)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "clip".into());
    let final_path = exp_dir.join(format!("{stem}-smart-{id}.mp4"));
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&final_path)
        .map_err(|e| Fail::Error(format!("cannot reserve the output name: {e}")))?;
    if let Err(e) = fs::rename(&partial, &final_path) {
        let _ = fs::remove_file(&final_path);
        return err(format!("publish failed: {e}"));
    }
    let bytes = fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
    let st: Vec<String> = stages
        .iter()
        .map(|(k, v)| format!("\"{k}\":{v:.2}"))
        .collect();
    let rows: Vec<String> = segs
        .iter()
        .map(|s| {
            format!(
                "{{\"kind\":\"{:?}\",\"frames\":{},\"why\":\"{}\"}}",
                s.kind,
                s.frames(),
                s.why
            )
        })
        .collect();
    let report = format!(
        "{{\"run_id\":\"{id}\",\"fps\":{fps},\"frames_copied\":{copied},\"frames_encoded\":{encoded},\"output_bytes\":{bytes},\"stages_s\":{{{}}},\"total_s\":{:.2},\"segments\":[{}],\"output\":\"{}\"}}",
        st.join(","),
        ctx.started.elapsed().as_secs_f64(),
        rows.join(","),
        json_escape(&final_path.to_string_lossy())
    );
    drop(guard);
    Ok(Done {
        out: final_path,
        report,
    })
}

/// Removes the run's own work folder (and nothing else) when dropped; the path is checked to be a `.work-*` child of the experimental folder.
struct WorkGuard {
    dir: PathBuf,
    root: PathBuf,
}

impl Drop for WorkGuard {
    fn drop(&mut self) {
        let ok = self.dir.parent() == Some(self.root.as_path())
            && self
                .dir
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(".work-"));
        if ok {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

/// Removes a temporary file of this run when dropped (after a successful publish the file no longer exists).
struct FileGuard(PathBuf);

impl Drop for FileGuard {
    fn drop(&mut self) {
        if self
            .0
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(".partial-"))
        {
            let _ = fs::remove_file(&self.0);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let code = match real_main(&args) {
        Ok(d) => {
            println!("{}", d.report);
            if !d.out.as_os_str().is_empty() {
                eprintln!("published: {}", d.out.display());
            }
            0
        }
        Err(Fail::Error(m)) => {
            eprintln!("error: {m}");
            1
        }
        Err(Fail::Refused(m)) => {
            eprintln!("REFUSED: {m}");
            2
        }
        Err(Fail::Cancelled) => {
            eprintln!("CANCELLED: no output was published");
            3
        }
        Err(Fail::Verification(m)) => {
            eprintln!("VERIFICATION FAILED: {m} (nothing was published)");
            4
        }
    };
    std::process::exit(code);
}

fn real_main(args: &[String]) -> R<Done> {
    let need = |n: &str| arg(args, n).ok_or_else(|| Fail::Error(format!("{n} is required")));
    let dir = PathBuf::from(need("--ffmpeg-dir")?);
    let ctx = Ctx {
        ffmpeg: dir.join("ffmpeg.exe"),
        ffprobe: dir.join("ffprobe.exe"),
        started: Instant::now(),
        cancel_after: arg(args, "--cancel-after-s").and_then(|s| s.parse().ok()),
    };
    let o = Opts {
        src: need("--src")?,
        ranges: parse_ranges(&need("--ranges")?)?,
        exp_dir: PathBuf::from(need("--experimental-dir")?),
        cq: arg(args, "--cq").and_then(|s| s.parse().ok()).unwrap_or(14),
        plan_only: args.iter().any(|a| a == "--plan-only"),
    };
    execute(&ctx, &o)
}
