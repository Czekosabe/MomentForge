//! The FFmpeg helper that encodes the video stream: raw BGRA frames go in through a pipe, a fragmented MP4 (`*.part`) comes out. The helper runs in a Job Object
//! (`proc-job`), so it can never outlive the recorder. A fragmented file stays playable up to the last fragment after a crash, which is what makes the
//! recovery step possible; finishing a segment is a separate remux into a normal MP4 ([`mux_segment`]).
//!
//! Only locally installed, pinned FFmpeg is started; nothing is downloaded and no network address is ever passed.

use crate::RecError;
use crate::time::Fps;
use proc_job::Job;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoEncoderKind {
    /// NVIDIA hardware encoder (the machine of the owner).
    Nvenc,
    /// AMD hardware encoder.
    Amf,
    /// Software fallback, available in every build of the pinned FFmpeg (CPU cost!).
    OpenH264,
}

impl VideoEncoderKind {
    pub fn codec_name(self) -> &'static str {
        match self {
            VideoEncoderKind::Nvenc => "h264_nvenc",
            VideoEncoderKind::Amf => "h264_amf",
            VideoEncoderKind::OpenH264 => "libopenh264",
        }
    }
}

#[derive(Debug, Clone)]
pub struct EncoderConfig {
    pub ffmpeg: PathBuf,
    pub width: usize,
    pub height: usize,
    pub fps: Fps,
    pub video_kbps: u32,
    pub kind: VideoEncoderKind,
    /// Seconds between key frames, which is also the fragment length: at most this much video is lost in a crash.
    pub fragment_seconds: u32,
    pub out_part: PathBuf,
    pub log: PathBuf,
}

/// The FFmpeg arguments (without the executable). Pure, so it can be tested without starting anything.
pub fn video_args(c: &EncoderConfig) -> Vec<OsString> {
    let gop = (c.fps.nominal() * c.fragment_seconds.max(1)).to_string();
    let kbps = c.video_kbps.max(50);
    let mut a: Vec<String> = vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-loglevel".into(),
        "warning".into(),
        // never overwrite: an existing `.part` may be the only copy of an interrupted recording
        "-n".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "bgra".into(),
        "-s".into(),
        format!("{}x{}", c.width, c.height),
        "-framerate".into(),
        c.fps.to_ffmpeg(),
        "-i".into(),
        "pipe:0".into(),
        "-vf".into(),
        "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p".into(),
        "-c:v".into(),
        c.kind.codec_name().into(),
    ];
    match c.kind {
        VideoEncoderKind::Nvenc => {
            a.extend(["-preset", "p4", "-rc", "cbr", "-bf", "0"].map(String::from));
        }
        VideoEncoderKind::Amf => {
            a.extend(["-usage", "lowlatency", "-rc", "cbr"].map(String::from));
        }
        VideoEncoderKind::OpenH264 => {
            a.extend(["-rc_mode", "bitrate"].map(String::from));
        }
    }
    a.extend([
        "-b:v".to_string(),
        format!("{kbps}k"),
        "-maxrate".to_string(),
        format!("{}k", kbps + kbps / 10),
        "-bufsize".to_string(),
        format!("{}k", kbps),
        "-g".to_string(),
        gop,
        "-colorspace".to_string(),
        "bt709".to_string(),
        "-color_primaries".to_string(),
        "bt709".to_string(),
        "-color_trc".to_string(),
        "bt709".to_string(),
        "-color_range".to_string(),
        "tv".to_string(),
        "-movflags".to_string(),
        "frag_keyframe+empty_moov+default_base_moof".to_string(),
        "-f".to_string(),
        "mp4".to_string(),
    ]);
    let mut out: Vec<OsString> = a.into_iter().map(OsString::from).collect();
    out.push(c.out_part.clone().into_os_string());
    out
}

/// A running encoder helper. Dropping it terminates the helper (the Job Object has `KILL_ON_JOB_CLOSE`).
#[derive(Debug)]
pub struct VideoEncoder {
    job: Arc<Job>,
    child: Child,
    stdin: Option<ChildStdin>,
    log: PathBuf,
    epoch: Instant,
    /// Milliseconds since `epoch` (+1) at which the current write began; 0 while no write is in progress.
    busy_since: Arc<AtomicU64>,
    stall_ms: Arc<AtomicU64>,
    stalled: Arc<AtomicBool>,
    watchdog_stop: Arc<AtomicBool>,
}

/// How long a single frame write may block before the helper is considered stuck and is terminated.
pub const DEFAULT_STALL_MS: u64 = 15_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodeOutcome {
    pub exit_code: Option<i32>,
    /// True when the helper had to be terminated because it did not finish in time.
    pub terminated: bool,
    /// The last bytes of the helper's log (bounded), for diagnostics.
    pub log_tail: String,
}

impl VideoEncoder {
    pub fn start(c: &EncoderConfig) -> Result<Self, RecError> {
        let log = File::create(&c.log)?;
        let job = Job::new_kill_on_close()
            .map_err(|e| RecError(format!("cannot create a job object (error {e})")))?;
        let mut cmd = Command::new(&c.ffmpeg);
        cmd.args(video_args(c))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log));
        let mut child = proc_job::spawn_in_job(&job, &mut cmd).map_err(RecError)?;
        let stdin = child.stdin.take();
        crate::trace::set_helper_pid(child.id());
        let job = Arc::new(job);
        let epoch = Instant::now();
        let busy_since = Arc::new(AtomicU64::new(0));
        let stall_ms = Arc::new(AtomicU64::new(DEFAULT_STALL_MS));
        let stalled = Arc::new(AtomicBool::new(false));
        let watchdog_stop = Arc::new(AtomicBool::new(false));
        {
            // the watchdog: a helper that is alive but no longer reads its input would block the writer forever
            let (job, busy, limit, stalled, stop) = (
                Arc::clone(&job),
                Arc::clone(&busy_since),
                Arc::clone(&stall_ms),
                Arc::clone(&stalled),
                Arc::clone(&watchdog_stop),
            );
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(50));
                    let b = busy.load(Ordering::Relaxed);
                    if b != 0 {
                        let now = u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
                        if now.saturating_sub(b - 1) > limit.load(Ordering::Relaxed) {
                            stalled.store(true, Ordering::Relaxed);
                            job.terminate(1);
                            break;
                        }
                    }
                }
            });
        }
        Ok(VideoEncoder {
            job,
            child,
            stdin,
            log: c.log.clone(),
            epoch,
            busy_since,
            stall_ms,
            stalled,
            watchdog_stop,
        })
    }

    /// Changes the stall limit (milliseconds a single write may block). Tests use a short one.
    pub fn set_stall_ms(&self, ms: u64) {
        self.stall_ms.store(ms.max(1), Ordering::Relaxed);
    }

    /// A handle on the stall limit (milliseconds), so that ANOTHER thread can shorten it: a stop during the start-up must not wait for the full limit of a
    /// helper that does not read its input (Task 041, L-289).
    pub fn stall_limit_handle(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.stall_ms)
    }

    /// True when the watchdog terminated the helper because a write did not complete in time.
    pub fn was_stalled(&self) -> bool {
        self.stalled.load(Ordering::Relaxed)
    }

    /// Writes one raw frame. An error means the helper is gone (broken pipe): the caller must stop and keep what exists.
    pub fn write_frame(&mut self, frame: &[u8]) -> Result<(), RecError> {
        let Some(s) = self.stdin.as_mut() else {
            return Err(RecError("the encoder input is already closed".into()));
        };
        let began = u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX - 1);
        self.busy_since.store(began + 1, Ordering::Relaxed);
        let r = s.write_all(frame);
        self.busy_since.store(0, Ordering::Relaxed);
        r.map_err(|e| {
            if self.stalled.load(Ordering::Relaxed) {
                RecError(format!(
                    "the encoder helper stopped consuming frames for more than {} ms and was terminated ({e})",
                    self.stall_ms.load(Ordering::Relaxed)
                ))
            } else {
                RecError(format!("the encoder pipe is closed: {e}"))
            }
        })
    }

    /// True while the helper process is still running.
    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Closes the input, waits up to `timeout` for the helper to flush and exit, terminates it otherwise.
    pub fn finish(mut self, timeout: Duration) -> EncodeOutcome {
        drop(self.stdin.take());
        let deadline = Instant::now() + timeout;
        let mut terminated = false;
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Ok(None) => {
                    self.job.terminate(1);
                    terminated = true;
                    break self.child.wait().ok();
                }
                Err(_) => break None,
            }
        };
        EncodeOutcome {
            exit_code: status.and_then(|s| s.code()),
            terminated,
            log_tail: read_tail(&self.log, 4096),
        }
    }

    /// Fault injection for tests: terminates the helper process but keeps the handle, so the next write fails like it would after a real helper crash.
    pub fn terminate_helper(&mut self) {
        self.job.terminate(1);
        let _ = self.child.wait();
    }

    /// Terminates the helper at once (a simulated crash in tests, or an emergency stop). The `.part` file stays as it is.
    pub fn kill(mut self) {
        drop(self.stdin.take());
        self.job.terminate(1);
        let _ = self.child.wait();
    }
}

impl Drop for VideoEncoder {
    fn drop(&mut self) {
        self.watchdog_stop.store(true, Ordering::Relaxed);
    }
}

fn read_tail(path: &Path, max: u64) -> String {
    let Ok(mut f) = File::open(path) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if f.seek(SeekFrom::Start(len.saturating_sub(max))).is_err() {
        return String::new();
    }
    let mut buf = Vec::new();
    let _ = f.take(max).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

/// Rebuilds a normal MP4 from a fragmented `.part` and raw audio tracks (s16le mono). Writes `out` (never overwrites an existing file).
/// With `trim_to_shortest` (recovery after a crash: video and audio end at different moments) the longer stream is cut to the shorter.
#[derive(Debug, Clone)]
pub struct MuxSpec<'a> {
    pub ffmpeg: &'a Path,
    pub part: &'a Path,
    /// Raw s16le audio tracks (interleaved when `channels` > 1), in track order.
    pub pcm_tracks: &'a [PathBuf],
    pub sample_rate: u32,
    /// Channels of every track: 1 for the synthetic tones, 2 for captured audio (Task 029, `crate::audio`).
    pub channels: u32,
    pub out: &'a Path,
    pub trim_to_shortest: bool,
    pub log: &'a Path,
    pub timeout: Duration,
}

pub fn mux_segment(m: &MuxSpec<'_>) -> Result<EncodeOutcome, RecError> {
    let (ffmpeg, part, pcm_tracks, sample_rate, out, trim_to_shortest, log, timeout) = (
        m.ffmpeg,
        m.part,
        m.pcm_tracks,
        m.sample_rate,
        m.out,
        m.trim_to_shortest,
        m.log,
        m.timeout,
    );
    if out.exists() {
        return Err(RecError(format!(
            "{} already exists; refusing to overwrite",
            out.display()
        )));
    }
    let mut a: Vec<OsString> = [
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "warning",
        "-n",
        "-i",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    a.push(part.as_os_str().to_owned());
    for p in pcm_tracks {
        for s in ["-f", "s16le", "-ar"] {
            a.push(s.into());
        }
        a.push(sample_rate.to_string().into());
        a.push("-ac".into());
        a.push(m.channels.to_string().into());
        a.push("-i".into());
        a.push(p.as_os_str().to_owned());
    }
    a.push("-map".into());
    a.push("0:v:0".into());
    for i in 0..pcm_tracks.len() {
        a.push("-map".into());
        a.push(format!("{}:a:0", i + 1).into());
    }
    for s in ["-c:v", "copy"] {
        a.push(s.into());
    }
    if !pcm_tracks.is_empty() {
        for s in ["-c:a", "aac", "-b:a", "128k"] {
            a.push(s.into());
        }
    }
    if trim_to_shortest {
        a.push("-shortest".into());
    }
    for s in ["-movflags", "+faststart", "-f", "mp4"] {
        a.push(s.into());
    }
    // the output is written under a temporary name and renamed only after a successful exit: a failed or interrupted run
    // never leaves a partial file under the final name (which would also block every retry)
    let tmp = {
        let name = out
            .file_name()
            .ok_or_else(|| RecError("the output path has no file name".into()))?
            .to_string_lossy()
            .into_owned();
        out.with_file_name(format!("{name}.tmp"))
    };
    if tmp.exists() {
        // a leftover of an earlier failed run of this very function (the name is not used for anything else)
        fs::remove_file(&tmp)?;
    }
    a.push(tmp.as_os_str().to_owned());

    let logf = File::create(log)?;
    let job = Job::new_kill_on_close()
        .map_err(|e| RecError(format!("cannot create a job object (error {e})")))?;
    let mut cmd = Command::new(ffmpeg);
    cmd.args(a)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(logf));
    let mut child = proc_job::spawn_in_job(&job, &mut cmd).map_err(RecError)?;
    let deadline = Instant::now() + timeout;
    let mut terminated = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                job.terminate(1);
                terminated = true;
                break child.wait().ok();
            }
            Err(_) => break None,
        }
    };
    let exit_code = status.and_then(|s| s.code());
    let produced = fs::metadata(&tmp).map(|m| m.len() > 0).unwrap_or(false);
    if exit_code == Some(0) && !terminated && produced && !out.exists() {
        fs::rename(&tmp, out)?;
    } else {
        let _ = fs::remove_file(&tmp);
    }
    Ok(EncodeOutcome {
        exit_code,
        terminated,
        log_tail: read_tail(log, 4096),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(kind: VideoEncoderKind) -> EncoderConfig {
        EncoderConfig {
            ffmpeg: PathBuf::from("ffmpeg.exe"),
            width: 640,
            height: 360,
            fps: Fps::new(30, 1).unwrap_or_else(|_| unreachable!()),
            video_kbps: 4000,
            kind,
            fragment_seconds: 1,
            out_part: PathBuf::from("x.mp4.part"),
            log: PathBuf::from("x.log"),
        }
    }

    fn text(c: &EncoderConfig) -> Vec<String> {
        video_args(c)
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn arguments_never_contain_a_network_address_or_an_input_other_than_the_pipe() {
        for k in [
            VideoEncoderKind::Nvenc,
            VideoEncoderKind::Amf,
            VideoEncoderKind::OpenH264,
        ] {
            let a = text(&cfg(k));
            let inputs: Vec<&String> = a
                .iter()
                .enumerate()
                .filter(|(_, s)| *s == "-i")
                .filter_map(|(i, _)| a.get(i + 1))
                .collect();
            assert_eq!(inputs, vec!["pipe:0"]);
            assert!(!a.iter().any(|s| s.contains("://")), "{a:?}");
            assert_eq!(a.last().map(String::as_str), Some("x.mp4.part"));
        }
    }

    #[test]
    fn the_fragment_length_is_the_key_frame_interval_and_the_file_is_fragmented() {
        let mut c = cfg(VideoEncoderKind::Nvenc);
        c.fragment_seconds = 2;
        let a = text(&c);
        let g = a.iter().position(|s| s == "-g").and_then(|i| a.get(i + 1));
        assert_eq!(g.map(String::as_str), Some("60"));
        assert!(
            a.iter()
                .any(|s| s.contains("frag_keyframe") && s.contains("empty_moov"))
        );
    }

    #[test]
    fn codec_options_follow_the_kind() {
        assert!(text(&cfg(VideoEncoderKind::Nvenc)).contains(&"h264_nvenc".to_string()));
        assert!(text(&cfg(VideoEncoderKind::Amf)).contains(&"h264_amf".to_string()));
        let o = text(&cfg(VideoEncoderKind::OpenH264));
        assert!(o.contains(&"libopenh264".to_string()) && !o.contains(&"-preset".to_string()));
    }

    #[test]
    fn bitrate_has_a_floor_and_a_cap_close_to_it() {
        let mut c = cfg(VideoEncoderKind::Nvenc);
        c.video_kbps = 1;
        let a = text(&c);
        let at = |k: &str| {
            a.iter()
                .position(|s| s == k)
                .and_then(|i| a.get(i + 1))
                .cloned()
        };
        assert_eq!(at("-b:v").as_deref(), Some("50k"));
        assert_eq!(at("-maxrate").as_deref(), Some("55k"));
    }

    #[test]
    fn starting_a_missing_ffmpeg_is_an_error_not_a_panic() {
        let dir = std::env::temp_dir();
        let mut c = cfg(VideoEncoderKind::Nvenc);
        c.ffmpeg = dir.join("mf-no-such-ffmpeg.exe");
        c.log = dir.join(format!("mf-enc-test-{}.log", std::process::id()));
        let r = VideoEncoder::start(&c);
        assert!(r.is_err());
        let _ = std::fs::remove_file(&c.log); // the log this test just created
    }

    #[test]
    fn mux_refuses_to_overwrite() {
        let dir = std::env::temp_dir();
        let out = dir.join(format!("mf-mux-exists-{}.mp4", std::process::id()));
        let _ = std::fs::write(&out, b"x");
        let r = mux_segment(&MuxSpec {
            ffmpeg: Path::new("ffmpeg.exe"),
            part: Path::new("a.part"),
            pcm_tracks: &[],
            sample_rate: 48_000,
            channels: 1,
            out: &out,
            trim_to_shortest: false,
            log: &dir.join("mf-mux-exists.log"),
            timeout: Duration::from_secs(1),
        });
        assert!(r.is_err());
        assert_eq!(std::fs::read(&out).ok().as_deref(), Some(&b"x"[..]));
        let _ = std::fs::remove_file(&out); // the file this test created
    }
}
