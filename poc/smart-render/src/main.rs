//! `mf-smartrender` — EXPERIMENTAL smart-render command (Task 021, D-120). Not part of the application, not offered in any UI, off by default.
//!
//! Copies whole closed GOPs of an H.264 MP4 and re-encodes only the frames at the edges of each range (NVENC, the source's profile/level/B-frame setting), then
//! publishes the result ONLY into an explicitly named experimental folder, ONLY when the independent validator accepted exactly this result. The source is
//! opened read-only; an existing file is never overwritten; a failure, refusal or cancellation leaves no output behind.
//!
//! Contract (Task 022, D): PLAN -> WORK (a hidden `.work-<id>` folder with an owner marker; the candidate is a working artifact there, never in the library
//! folder) -> CLOSED CANDIDATE (flushed, SHA-256) -> REQUIRED VALIDATION (the independent validator, a child process in a Job Object with a time limit) ->
//! SEAL CHECK (operation id, validator version and file hash, source and result SHA-256 re-computed HERE, plan, the complete set of required checks) ->
//! PUBLISH (hard link, atomic, never overwrites; the candidate is re-hashed right before) -> or a refusal with nothing published.
//! An interrupted run leaves only its own `.work-*` folder; the next run removes it when its owner process is gone (owner marker, never anything else).
//!
//! Usage: `mf-smartrender --ffmpeg-dir D --src FILE --ranges a-b,c-d --experimental-dir E --validator-python PY --validator-script task022-verify.py
//!         [--cq 14] [--cancel-after-s N] [--plan-only] [--recover-only] [--step-timeout-s 900] [--validator-timeout-s 1500]`
//! (`a`, `b` in milliseconds of the container timeline, `[a, b)`; the folder name must contain `smart-experimental`). Python is an independent TEST tool of
//! this laboratory module; MomentForge itself does not need it. `--hold-at encode|copy|mux|validate|prepublish` is a test hook (waits there until killed or until `RELEASE-<stage>` appears in the work folder).
//! Exit codes: 0 published (or plan printed), 1 error, 2 refused (source class / parameter sets), 3 cancelled, 4 verification failed (nothing published).
//!
//! External processes: the pinned LGPL `ffmpeg` set of `tools/ffmpeg-lgpl` (verified against `editor::exact::HELPER_PINS` and held open for the whole run, see
//! ADR 0033), `ffprobe` (pinned here by SHA-256), the validator interpreter. Every helper runs through `proc_job` (kill-on-close Job Object, time limit).

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use proc_job::{HelperEnd, HelperSpec, Job, ProcessIdentity, run_helper, spawn_in_job};

#[allow(dead_code)]
#[path = "../../../crates/player-ffmpeg/src/sha256.rs"]
mod sha256;

/// SHA-256 of `ffprobe.exe` of the pinned BtbN n8.1.3-1018 LGPL build (`ffprobe.exe` is not in `HELPER_PINS`, which lists what `ffmpeg.exe` loads).
const FFPROBE_SHA256: &str = "1FE13B4565AE136E4F37BC9D6E1F9BF1FFD8986655E95E6B7AE50283F36D9342";
/// The validator version this module accepts a seal of (the validator's own script hash is recorded in the seal and re-computed here).
const VALIDATOR_VERSION: &str = "task022-verify v2.1";
/// Required checks of the validator: 14 fixed ones + 3 per audio track (a seal that carries fewer is not accepted).
const REQUIRED_FIXED: usize = 14;
const REQUIRED_PER_TRACK: usize = 3;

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

#[derive(Debug)]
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
    /// The verified, held FFmpeg set (the files cannot be replaced while the run lasts).
    _tools: editor::exact::HelperTools,
    started: Instant,
    cancel_after: Option<f64>,
    step_timeout: Duration,
    hold_at: Option<String>,
}

impl Ctx {
    fn check_cancel(&self) -> R<()> {
        match self.cancel_after {
            Some(s) if self.started.elapsed().as_secs_f64() > s => Err(Fail::Cancelled),
            _ => Ok(()),
        }
    }

    /// Runs a helper to its end inside a kill-on-close Job Object with the step time limit; cancel is honoured within 50 ms.
    fn run_limited(
        &self,
        exe: &Path,
        args: &[String],
        timeout: Duration,
    ) -> R<(Vec<u8>, String, i32)> {
        let mut spec = HelperSpec::new(exe, args.iter().map(OsString::from).collect());
        spec.timeout = Some(timeout);
        spec.max_stdout_bytes = 128 << 20;
        spec.max_line_bytes = 1 << 16;
        spec.max_stderr_bytes = 8 << 20; // bounded; `trace_headers` writes the parameter sets to stderr
        let mut text = String::new();
        let cancel = || {
            self.cancel_after
                .is_some_and(|s| self.started.elapsed().as_secs_f64() > s)
        };
        let out = run_helper(&spec, &cancel, &mut |l| {
            text.push_str(l);
            text.push('\n');
        })
        .map_err(|e| Fail::Error(format!("cannot run {}: {e}", exe.display())))?;
        match out.end {
            HelperEnd::Exited(code) => Ok((text.into_bytes(), out.stderr_tail, code)),
            HelperEnd::Cancelled => Err(Fail::Cancelled),
            HelperEnd::TimedOut => err(format!(
                "{} did not finish within {} s (terminated)",
                exe.display(),
                timeout.as_secs()
            )),
            HelperEnd::OutputLimit => err(format!(
                "{} produced more output than the limit (terminated)",
                exe.display()
            )),
        }
    }

    fn run(&self, exe: &Path, args: &[String]) -> R<(Vec<u8>, String)> {
        let (stdout, stderr, code) = self.run_limited(exe, args, self.step_timeout)?;
        if code != 0 {
            let tail: String = stderr
                .chars()
                .rev()
                .take(300)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            return err(format!(
                "{} failed (exit code {code}): {tail}",
                exe.display()
            ));
        }
        Ok((stdout, stderr))
    }

    /// Test hook: waits at the named stage (a marker file tells the harness it is there) until the process is killed or cancelled.
    fn hold(&self, stage: &str, work: &Path) -> R<()> {
        if self.hold_at.as_deref() != Some(stage) {
            return Ok(());
        }
        let _ = fs::write(work.join(format!("HOLD-{stage}")), stage);
        let until = Instant::now() + Duration::from_secs(600);
        while Instant::now() < until && !work.join(format!("RELEASE-{stage}")).exists() {
            self.check_cancel()?;
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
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
    let job = Job::new_kill_on_close()
        .map_err(|e| Fail::Error(format!("cannot create the job (error {e})")))?;
    let mut cmd = Command::new(&ctx.ffmpeg);
    cmd.args([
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
    .stderr(Stdio::null());
    let mut child = spawn_in_job(&job, &mut cmd)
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
        ctx.check_cancel()?;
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
    recover_only: bool,
    validator_python: Option<PathBuf>,
    validator_script: Option<PathBuf>,
    validator_timeout: Duration,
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
    let recovered = recover_stale(&exp_dir);
    // The source's SHA-256 is taken from the very beginning, on its own thread (parallel to the work). The validator hashes the source before AND after its
    // checks; the seal is accepted only when all of them are the same content, so a source that changes during the operation is refused.
    let src_hash_job = if o.recover_only || o.plan_only {
        None
    } else {
        let path = PathBuf::from(&o.src);
        Some(std::thread::spawn(move || {
            sha256::sha256_file(&path).map(|h| h.to_ascii_lowercase())
        }))
    };
    if o.recover_only {
        return Ok(Done {
            out: PathBuf::new(),
            report: format!(
                "{{\"recover_only\":true,\"removed\":{},\"left_unclear\":{}}}",
                recovered.0, recovered.1
            ),
        });
    }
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
    write_owner_marker(&work, &id)?;
    // the candidate is a WORKING ARTIFACT inside the hidden work folder: it never has a name the library could take for a clip
    let partial = work.join("candidate.work");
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
        ctx.hold(
            if s.kind == SegmentKind::Encode {
                "encode"
            } else {
                "copy"
            },
            &work,
        )?;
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
    ctx.hold("mux", &work)?;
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
    let has_audio = !audio_args.is_empty();
    // audio_args = [-i audio -map 1:a]; the extra input has to precede the output options.
    let (audio_in, audio_map) = audio_args.split_at(audio_args.len().min(2));
    a.extend(audio_in.iter().cloned());
    if has_audio {
        // Track identity (Task 022, L-154): the language / title / handler tags of every source audio track travel with it.
        a.extend(["-i".to_string(), src.to_string()]);
    }
    a.extend(audio_map.iter().cloned());
    if has_audio {
        for k in 0..audio.len() {
            a.extend([format!("-map_metadata:s:a:{k}"), format!("2:s:a:{k}")]);
        }
    }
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
    // `-map 0`: every stream is decoded (ffmpeg's default would pick one video and ONE audio track)
    let (_, dec_err) = ctx.ff(&[
        "-hide_banner",
        "-v",
        "error",
        "-nostdin",
        "-i",
        &p,
        "-map",
        "0",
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
    // --- close the candidate: flush to disk, identify it (SHA-256) -----------------------------------------------------------------------------------
    ctx.check_cancel()?;
    let t = Instant::now();
    fs::OpenOptions::new()
        .write(true)
        .open(&partial)
        .and_then(|f| f.sync_all())
        .map_err(|e| Fail::Error(format!("cannot flush the candidate: {e}")))?;
    let cand_bytes = fs::metadata(&partial).map(|m| m.len()).unwrap_or(0);
    let cand_hash = hash_file(&partial)?;
    stages.push(("close_candidate", t.elapsed().as_secs_f64()));
    // --- REQUIRED VALIDATION: the independent validator checks THIS closed candidate against THIS source and THIS plan ---------------------------------------
    ctx.hold("validate", &work)?;
    let t = Instant::now();
    let seal = validate(ctx, o, &work, &partial, &id)?;
    stages.push(("validate", t.elapsed().as_secs_f64()));
    // --- seal check: every claim of the validator is compared with facts measured HERE ------------------------------------------------------------------
    let t = Instant::now();
    let src_hash = src_hash_job
        .ok_or_else(|| Fail::Error("the source hash was not started".into()))?
        .join()
        .map_err(|_| Fail::Error("the source hashing thread failed".into()))?
        .map_err(|e| Fail::Error(format!("cannot hash the source: {e}")))?;
    let expect = SealExpect {
        op_id: &id,
        ranges: &o.ranges,
        frames: total_frames,
        audio_tracks: audio.len(),
        source_hash: &src_hash,
        source_bytes: fs::metadata(src).map(|m| m.len()).unwrap_or(0),
        result_hash: &cand_hash,
        result_bytes: cand_bytes,
        script_hash: &hash_file(o.validator_script.as_deref().unwrap_or(Path::new("")))?,
        helpers_hash: &helpers_digest(o.validator_script.as_deref().unwrap_or(Path::new("")))?,
    };
    check_seal(&seal, &expect, &work.join("evidence.json"))?;
    stages.push(("seal_check", t.elapsed().as_secs_f64()));
    // --- publish: the candidate is re-hashed right before; a hard link reserves the final name atomically and never replaces anything ----------------------
    ctx.hold("prepublish", &work)?;
    ctx.check_cancel()?;
    let t = Instant::now();
    if hash_file(&partial)? != cand_hash {
        return Err(Fail::Verification(
            "the candidate changed after it was verified (nothing was published)".into(),
        ));
    }
    let stem = Path::new(src)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "clip".into());
    let final_path = publish_no_overwrite(&exp_dir, &stem, &id, &partial)?;
    stages.push(("publish", t.elapsed().as_secs_f64()));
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
        "{{\"run_id\":\"{id}\",\"fps\":{fps},\"frames_copied\":{copied},\"frames_encoded\":{encoded},\"output_bytes\":{bytes},\"validated\":{{\"validator\":\"{VALIDATOR_VERSION}\",\"checks_passed\":{},\"result_sha256\":\"{}\"}},\"recovered_stale_work\":{},\"ffprobe_sha256_pinned\":true,\"stages_s\":{{{}}},\"total_s\":{:.2},\"segments\":[{}],\"output\":\"{}\"}}",
        seal.get("passed").map_or("0", String::as_str),
        cand_hash.to_ascii_lowercase(),
        recovered.0,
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

/// A canonical Windows path without the verbatim prefix (drive paths and UNC paths).
fn plain_path(p: &Path) -> PathBuf {
    let t = p.to_string_lossy();
    if let Some(rest) = t.strip_prefix(r"\?\UNC\") {
        PathBuf::from(format!(r"\{rest}"))
    } else if let Some(rest) = t.strip_prefix(r"\?\") {
        PathBuf::from(rest.to_string())
    } else {
        p.to_path_buf()
    }
}

fn hash_file(p: &Path) -> R<String> {
    sha256::sha256_file(p)
        .map(|h| h.to_ascii_lowercase())
        .map_err(|e| Fail::Error(format!("cannot hash {}: {e}", p.display())))
}

/// `.work-<id>/owner.json`: which process owns the folder (process id + creation time: Windows reuses ids, the pair does not repeat while the machine runs).
fn write_owner_marker(work: &Path, id: &str) -> R<()> {
    let me = ProcessIdentity::current();
    let text = format!(
        "{{\"tool\":\"mf-smartrender\",\"run_id\":\"{id}\",\"pid\":{},\"start\":{}}}",
        me.pid, me.start
    );
    fs::write(work.join("owner.json"), text).map_err(|e| Fail::Error(format!("owner marker: {e}")))
}

fn marker_field(text: &str, key: &str) -> Option<u64> {
    let i = text.find(&format!("\"{key}\":"))? + key.len() + 3;
    let digits: String = text[i..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Removes the `.work-*` folders of THIS tool whose owner process is gone. Only a folder with a valid owner marker (`tool` = mf-smartrender) of a dead process is
/// removed; a folder without a readable marker, or of a living owner, is left alone. -> (removed, left because unclear)
fn recover_stale(exp_dir: &Path) -> (usize, usize) {
    let (mut removed, mut unclear) = (0, 0);
    let Ok(rd) = fs::read_dir(exp_dir) else {
        return (0, 0);
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with(".work-") || !e.path().is_dir() {
            continue;
        }
        let text = fs::read_to_string(e.path().join("owner.json")).unwrap_or_default();
        let ours = text.contains("\"tool\":\"mf-smartrender\"");
        match (
            ours,
            marker_field(&text, "pid"),
            marker_field(&text, "start"),
        ) {
            (true, Some(pid), Some(start)) => {
                let alive = ProcessIdentity {
                    pid: u32::try_from(pid).unwrap_or(0),
                    start,
                }
                .is_alive();
                if alive {
                    continue;
                }
                if fs::remove_dir_all(e.path()).is_ok() {
                    removed += 1;
                } else {
                    unclear += 1;
                }
            }
            _ => unclear += 1,
        }
    }
    (removed, unclear)
}

/// Runs the independent validator on the closed candidate. -> the parsed seal (`key=value` lines) when the validator accepted the candidate.
fn validate(
    ctx: &Ctx,
    o: &Opts,
    work: &Path,
    candidate: &Path,
    id: &str,
) -> R<BTreeMap<String, String>> {
    let (Some(py), Some(script)) = (&o.validator_python, &o.validator_script) else {
        return Err(Fail::Verification(
            "no validator configured (--validator-python and --validator-script are required): nothing is published without the required validation".into(),
        ));
    };
    let ranges: Vec<String> = o.ranges.iter().map(|(a, b)| format!("{a}-{b}")).collect();
    let ev = work.join("evidence.json");
    let args: Vec<String> = vec![
        "-I".into(),
        "-X".into(),
        "utf8".into(),
        script.to_string_lossy().into_owned(),
        "verify".into(),
        "--ffmpeg-dir".into(),
        ctx.ffmpeg
            .parent()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default(),
        "--src".into(),
        o.src.clone(),
        "--out".into(),
        candidate.to_string_lossy().into_owned(),
        "--ranges".into(),
        ranges.join(","),
        "--op-id".into(),
        id.into(),
        "--work".into(),
        work.join("validator").to_string_lossy().into_owned(),
        "--report".into(),
        ev.to_string_lossy().into_owned(),
    ];
    let (stdout, stderr, code) = ctx.run_limited(py, &args, o.validator_timeout)?;
    let seal_text = fs::read_to_string(work.join("evidence.json.seal")).unwrap_or_default();
    if code != 0 {
        let out = String::from_utf8_lossy(&stdout);
        let failed: Vec<&str> = out
            .lines()
            .filter(|l| l.contains("\"id\":"))
            .map(str::trim)
            .take(6)
            .collect();
        return Err(Fail::Verification(format!(
            "the independent validator rejected the candidate (exit code {code}): {} {}",
            failed.join(" "),
            stderr.trim().chars().take(200).collect::<String>()
        )));
    }
    let mut m = BTreeMap::new();
    for l in seal_text.lines() {
        if let Some((k, v)) = l.split_once('=') {
            m.insert(k.to_string(), v.to_string());
        }
    }
    if m.is_empty() {
        return Err(Fail::Verification(
            "the validator left no seal (nothing was published)".into(),
        ));
    }
    Ok(m)
}

/// Digest of the two laboratory modules the validator loads (`task020-smart-poc.py`, `task020-gop-scan.py`, next to the validator script): SHA-256 of the
/// concatenated lower-case hex SHA-256 values, in that order. Must equal `helpers_digest()` of the validator.
fn helpers_digest(script: &Path) -> R<String> {
    let dir = script.parent().unwrap_or_else(|| Path::new("."));
    let mut text = String::new();
    for n in ["task020-smart-poc.py", "task020-gop-scan.py"] {
        text.push_str(&hash_file(&dir.join(n))?);
    }
    Ok(sha256::sha256_hex(text.as_bytes()).to_ascii_lowercase())
}

struct SealExpect<'a> {
    op_id: &'a str,
    ranges: &'a [(i64, i64)],
    frames: usize,
    audio_tracks: usize,
    source_hash: &'a str,
    source_bytes: u64,
    result_hash: &'a str,
    result_bytes: u64,
    script_hash: &'a str,
    helpers_hash: &'a str,
}

/// Every claim of the validator's seal must equal what this module measured itself. Anything missing or different is a refusal.
fn check_seal(seal: &BTreeMap<String, String>, x: &SealExpect<'_>, evidence: &Path) -> R<()> {
    let get = |k: &str| seal.get(k).map(String::as_str).unwrap_or("");
    let ranges: Vec<String> = x.ranges.iter().map(|(a, b)| format!("{a}-{b}")).collect();
    let required = REQUIRED_FIXED + REQUIRED_PER_TRACK * x.audio_tracks;
    let mut bad: Vec<String> = Vec::new();
    let mut want = |name: &str, ok: bool| {
        if !ok {
            bad.push(name.to_string());
        }
    };
    want("schema", get("schema") == "2");
    want("validator version", get("validator") == VALIDATOR_VERSION);
    want(
        "validator script hash",
        get("script_sha256").eq_ignore_ascii_case(x.script_hash),
    );
    want(
        "validator helper modules hash",
        get("helpers_sha256").eq_ignore_ascii_case(x.helpers_hash),
    );
    want("operation id", get("op_id") == x.op_id);
    want("overall verdict", get("overall") == "PASS");
    want(
        "source identity",
        get("source_sha256").eq_ignore_ascii_case(x.source_hash)
            && get("source_bytes") == x.source_bytes.to_string(),
    );
    want(
        "result identity",
        get("result_sha256").eq_ignore_ascii_case(x.result_hash)
            && get("result_bytes") == x.result_bytes.to_string(),
    );
    want("plan (ranges)", get("ranges_ms") == ranges.join(","));
    want(
        "plan (frames)",
        get("frames_expected") == x.frames.to_string(),
    );
    want(
        "plan (audio tracks)",
        get("audio_tracks") == x.audio_tracks.to_string(),
    );
    want(
        "required checks",
        get("required") == required.to_string()
            && get("checks") == required.to_string()
            && get("passed") == required.to_string()
            && get("missing") == "0",
    );
    let ev_hash = hash_file(evidence).unwrap_or_default();
    want(
        "evidence file hash",
        !ev_hash.is_empty() && get("evidence_sha256").eq_ignore_ascii_case(&ev_hash),
    );
    if bad.is_empty() {
        Ok(())
    } else {
        Err(Fail::Verification(format!(
            "the validator's seal does not match this operation ({}); nothing was published",
            bad.join(", ")
        )))
    }
}

/// Publishes `candidate` as `<stem>-smart-<id>.mp4` in `dir` without ever replacing a file: a hard link fails when the name exists (a collision gets a numeric
/// suffix); where hard links are unavailable the name is reserved with `create_new` and the candidate is renamed over the reservation. The candidate is removed
/// after a successful link.
fn publish_no_overwrite(dir: &Path, stem: &str, id: &str, candidate: &Path) -> R<PathBuf> {
    for n in 0..100u32 {
        let name = if n == 0 {
            format!("{stem}-smart-{id}.mp4")
        } else {
            format!("{stem}-smart-{id}-{n}.mp4")
        };
        let target = dir.join(name);
        match fs::hard_link(candidate, &target) {
            Ok(()) => {
                let _ = fs::remove_file(candidate);
                return Ok(target);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => {
                // no hard links on this volume: reserve the name, then rename over the reservation (still never over somebody else's file)
                match fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)
                {
                    Ok(_) => {
                        if let Err(e) = fs::rename(candidate, &target) {
                            let _ = fs::remove_file(&target);
                            return err(format!("publish failed: {e}"));
                        }
                        return Ok(target);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return err(format!("cannot reserve the output name: {e}")),
                }
            }
        }
    }
    err("no free output name after 100 attempts")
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
    let tools = editor::exact::HelperTools::verify(Path::new(&need("--ffmpeg-dir")?))
        .map_err(|e| Fail::Error(format!("the FFmpeg tools are not the pinned set: {e}")))?;
    let dir = plain_path(&tools.dir);
    let ffprobe = dir.join("ffprobe.exe");
    if !hash_file(&ffprobe)?.eq_ignore_ascii_case(FFPROBE_SHA256) {
        return err("ffprobe.exe is not the pinned build");
    }
    let secs = |n: &str, d: u64| {
        Duration::from_secs(arg(args, n).and_then(|s| s.parse().ok()).unwrap_or(d))
    };
    let ctx = Ctx {
        ffmpeg: dir.join("ffmpeg.exe"),
        ffprobe,
        _tools: tools,
        started: Instant::now(),
        cancel_after: arg(args, "--cancel-after-s").and_then(|s| s.parse().ok()),
        step_timeout: secs("--step-timeout-s", 900),
        hold_at: arg(args, "--hold-at"),
    };
    let recover_only = args.iter().any(|a| a == "--recover-only");
    let o = Opts {
        src: if recover_only {
            arg(args, "--src").unwrap_or_default()
        } else {
            need("--src")?
        },
        ranges: if recover_only {
            Vec::new()
        } else {
            parse_ranges(&need("--ranges")?)?
        },
        exp_dir: PathBuf::from(need("--experimental-dir")?),
        cq: arg(args, "--cq").and_then(|s| s.parse().ok()).unwrap_or(14),
        plan_only: args.iter().any(|a| a == "--plan-only"),
        recover_only,
        validator_python: arg(args, "--validator-python")
            .map(|p| std::path::absolute(&p).unwrap_or_else(|_| PathBuf::from(p))),
        validator_script: arg(args, "--validator-script")
            .map(|p| std::path::absolute(&p).unwrap_or_else(|_| PathBuf::from(p))),
        validator_timeout: secs("--validator-timeout-s", 1500),
    };
    execute(&ctx, &o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mf-smart-test-{tag}-{}", now_id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn good_seal() -> (BTreeMap<String, String>, PathBuf, String) {
        let dir = temp_dir("seal");
        let ev = dir.join("evidence.json");
        fs::write(&ev, b"{}").unwrap();
        let h = hash_file(&ev).unwrap();
        let kv = [
            ("schema", "2"),
            ("validator", VALIDATOR_VERSION),
            ("script_sha256", "aa"),
            ("helpers_sha256", "dd"),
            ("op_id", "op-1234567"),
            ("overall", "PASS"),
            ("source_sha256", "bb"),
            ("source_bytes", "10"),
            ("result_sha256", "cc"),
            ("result_bytes", "5"),
            ("ranges_ms", "100-900,2000-3000"),
            ("frames_expected", "42"),
            ("audio_tracks", "2"),
            ("required", "20"),
            ("checks", "20"),
            ("passed", "20"),
            ("missing", "0"),
        ];
        let mut m: BTreeMap<String, String> = kv
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        m.insert("evidence_sha256".into(), h);
        (m, ev, "op-1234567".into())
    }

    fn expect<'a>(op: &'a str, ranges: &'a [(i64, i64)]) -> SealExpect<'a> {
        SealExpect {
            op_id: op,
            ranges,
            frames: 42,
            audio_tracks: 2,
            source_hash: "bb",
            source_bytes: 10,
            result_hash: "cc",
            result_bytes: 5,
            script_hash: "aa",
            helpers_hash: "dd",
        }
    }

    #[test]
    fn a_complete_matching_seal_is_accepted() {
        let (m, ev, op) = good_seal();
        let r = [(100, 900), (2000, 3000)];
        assert!(check_seal(&m, &expect(&op, &r), &ev).is_ok());
    }

    #[test]
    fn every_mismatch_of_the_seal_is_a_refusal() {
        let (good, ev, op) = good_seal();
        let r = [(100, 900), (2000, 3000)];
        let cases: [(&str, &str); 15] = [
            ("helpers_sha256", "00"),
            ("schema", "1"),
            ("validator", "task021-verify v2"),
            ("script_sha256", "00"),
            ("op_id", "other-operation"),
            ("overall", "FAIL"),
            ("source_sha256", "00"),
            ("result_sha256", "00"),
            ("result_bytes", "6"),
            ("ranges_ms", "100-900"),
            ("frames_expected", "41"),
            ("audio_tracks", "3"),
            ("required", "19"),
            ("passed", "19"),
            ("missing", "1"),
        ];
        for (k, v) in cases {
            let mut m = good.clone();
            m.insert(k.into(), v.into());
            assert!(
                check_seal(&m, &expect(&op, &r), &ev).is_err(),
                "a seal with {k}={v} must be refused"
            );
        }
        // a field that is absent altogether
        for k in good.keys() {
            let mut m = good.clone();
            m.remove(k);
            assert!(
                check_seal(&m, &expect(&op, &r), &ev).is_err(),
                "a seal without {k} must be refused"
            );
        }
        // evidence edited after it was sealed
        fs::write(&ev, b"{\"edited\":1}").unwrap();
        assert!(check_seal(&good, &expect(&op, &r), &ev).is_err());
    }

    #[test]
    fn publishing_never_replaces_an_existing_file_and_takes_the_next_name() {
        let dir = temp_dir("pub");
        let existing = dir.join("clip-smart-ID.mp4");
        fs::write(&existing, b"somebody else's clip").unwrap();
        let cand = dir.join("candidate.work");
        fs::write(&cand, b"verified bytes").unwrap();
        let got = publish_no_overwrite(&dir, "clip", "ID", &cand).unwrap();
        assert_eq!(got, dir.join("clip-smart-ID-1.mp4"));
        assert_eq!(fs::read(&existing).unwrap(), b"somebody else's clip");
        assert_eq!(fs::read(&got).unwrap(), b"verified bytes");
        assert!(!cand.exists(), "the candidate is gone after publication");
    }

    #[test]
    fn recovery_removes_only_own_folders_of_dead_owners() {
        let root = temp_dir("rec");
        // dead owner: a pid that cannot be a live process with that creation time
        let dead = root.join(".work-dead");
        fs::create_dir_all(&dead).unwrap();
        fs::write(
            dead.join("owner.json"),
            "{\"tool\":\"mf-smartrender\",\"run_id\":\"x\",\"pid\":4294967290,\"start\":1}",
        )
        .unwrap();
        // living owner: this very process
        let live = root.join(".work-live");
        fs::create_dir_all(&live).unwrap();
        write_owner_marker(&live, "live").unwrap();
        // no marker / foreign marker / not a work folder
        let nomark = root.join(".work-nomarker");
        fs::create_dir_all(&nomark).unwrap();
        let foreign = root.join(".work-foreign");
        fs::create_dir_all(&foreign).unwrap();
        fs::write(
            foreign.join("owner.json"),
            "{\"tool\":\"something-else\",\"pid\":4294967290,\"start\":1}",
        )
        .unwrap();
        let other = root.join("keep-me");
        fs::create_dir_all(&other).unwrap();
        fs::write(root.join("clip.mp4"), b"a published clip").unwrap();
        let (removed, unclear) = recover_stale(&root);
        assert_eq!((removed, unclear), (1, 2));
        assert!(!dead.exists());
        assert!(live.exists() && nomark.exists() && foreign.exists() && other.exists());
        assert_eq!(
            fs::read(root.join("clip.mp4")).unwrap(),
            b"a published clip"
        );
    }
}
