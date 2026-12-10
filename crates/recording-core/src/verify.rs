//! Independent verification of a finished file: it decodes the file again with FFmpeg and reads back what the synthetic sources put into it.
//! Nothing here trusts the recorder's own counters.

use crate::RecError;
use crate::synthetic;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq)]
pub struct VideoFacts {
    pub codec: String,
    pub width: usize,
    pub height: usize,
    /// The decoded frame indices in presentation order (`None`: the picture carried no readable index).
    pub indices: Vec<Option<u32>>,
    /// Presentation time of every frame in seconds, in presentation order.
    pub pts: Vec<f64>,
}

fn run_ffprobe(ffprobe: &Path, args: &[&str], file: &Path) -> Result<String, RecError> {
    let out = Command::new(ffprobe)
        .args(["-v", "error"])
        .args(args)
        .arg(file)
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        return Err(RecError(format!(
            "ffprobe failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Codec, size, the index of every frame and its presentation time.
pub fn video_facts(ffmpeg: &Path, ffprobe: &Path, file: &Path) -> Result<VideoFacts, RecError> {
    video_facts_with(ffmpeg, ffprobe, file, |luma, width, _| {
        synthetic::read_index(|x, y| luma[y * width + x])
    })
}

/// [`video_facts`] for the LOCAL pattern of [`synthetic::fill_local_bgra`] (Task 028 round 3).
pub fn video_facts_local(
    ffmpeg: &Path,
    ffprobe: &Path,
    file: &Path,
) -> Result<VideoFacts, RecError> {
    video_facts_with(ffmpeg, ffprobe, file, |luma, width, height| {
        synthetic::read_local_index(height, |x, y| luma[y * width + x])
    })
}

/// Decodes the file again and reads the index of every frame with `read(luma plane, width, height)`.
fn video_facts_with(
    ffmpeg: &Path,
    ffprobe: &Path,
    file: &Path,
    read: impl Fn(&[u8], usize, usize) -> Option<u32>,
) -> Result<VideoFacts, RecError> {
    let s = run_ffprobe(
        ffprobe,
        &[
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=codec_name,width,height",
            "-of",
            "csv=p=0",
        ],
        file,
    )?;
    let mut it = s.trim().split(',');
    let codec = it.next().unwrap_or("").to_string();
    let width: usize = it
        .next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| RecError("no video width".into()))?;
    let height: usize = it
        .next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| RecError("no video height".into()))?;
    let t = run_ffprobe(
        ffprobe,
        &[
            "-select_streams",
            "v:0",
            "-show_entries",
            "frame=pts_time",
            "-of",
            "csv=p=0",
        ],
        file,
    )?;
    let mut pts: Vec<f64> = t
        .lines()
        .filter_map(|l| l.trim().trim_end_matches(',').parse().ok())
        .collect();
    pts.sort_by(f64::total_cmp);

    let mut child = Command::new(ffmpeg)
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(file)
        .args([
            "-map",
            "0:v:0",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "gray",
            "-vsync",
            "passthrough",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut out = child
        .stdout
        .take()
        .ok_or_else(|| RecError("no decoder output".into()))?;
    let mut frame = vec![0u8; width * height];
    let mut indices = Vec::new();
    while out.read_exact(&mut frame).is_ok() {
        indices.push(read(&frame, width, height));
    }
    let _ = child.wait();
    Ok(VideoFacts {
        codec,
        width,
        height,
        indices,
        pts,
    })
}

/// Number of audio streams and, per stream, the click onsets in seconds (decoded to mono s16le at `sample_rate`).
pub fn audio_clicks(
    ffmpeg: &Path,
    ffprobe: &Path,
    file: &Path,
    sample_rate: u32,
) -> Result<Vec<Vec<f64>>, RecError> {
    let s = run_ffprobe(
        ffprobe,
        &[
            "-select_streams",
            "a",
            "-show_entries",
            "stream=index",
            "-of",
            "csv=p=0",
        ],
        file,
    )?;
    let n = s.lines().filter(|l| !l.trim().is_empty()).count();
    let mut all = Vec::new();
    for k in 0..n {
        let out = Command::new(ffmpeg)
            .args(["-v", "error", "-nostdin", "-i"])
            .arg(file)
            .args([
                "-map",
                &format!("0:a:{k}"),
                "-f",
                "s16le",
                "-ac",
                "1",
                "-ar",
                &sample_rate.to_string(),
                "-",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        let samples: Vec<i16> = out
            .stdout
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes(*c))
            .collect();
        all.push(synthetic::click_onsets(&samples, sample_rate));
    }
    Ok(all)
}

/// Locates `ffmpeg.exe` and `ffprobe.exe` in the pinned FFmpeg of the repository (`tools/ffmpeg-lgpl`), starting from `start` and walking up.
pub fn find_pinned_ffmpeg(start: &Path) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let mut dir = Some(start);
    while let Some(d) = dir {
        let root = d.join("tools").join("ffmpeg-lgpl");
        if let Ok(rd) = std::fs::read_dir(&root) {
            for v in rd.flatten() {
                if let Ok(rd2) = std::fs::read_dir(v.path()) {
                    for b in rd2.flatten() {
                        let bin = b.path().join("bin");
                        let (f, p) = (bin.join("ffmpeg.exe"), bin.join("ffprobe.exe"));
                        if f.exists() && p.exists() {
                            return Some((f, p));
                        }
                    }
                }
            }
        }
        dir = d.parent();
    }
    None
}
