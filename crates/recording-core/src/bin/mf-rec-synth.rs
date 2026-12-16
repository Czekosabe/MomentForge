#![forbid(unsafe_code)]
//! `mf-rec-synth` - command line of the synthetic recording of the recording core (Task 026). It records GENERATED pictures and tones only; it never captures
//! a screen, a microphone or an application. Used by the measurement scripts and for manual checks.
//!
//! ```text
//! mf-rec-synth record --ffmpeg <ffmpeg.exe> --out <new folder> [--seconds 5] [--width 1280] [--height 720] [--fps 30] [--kbps 6000]
//!                     [--encoder nvenc|amf|openh264] [--tracks 2] [--paced] [--cycles 1] [--queue 8]
//! mf-rec-synth recover --ffmpeg <ffmpeg.exe> --dir <folder of an interrupted recording> [--tracks 2]
//! mf-rec-synth verify --ffmpeg <ffmpeg.exe> --ffprobe <ffprobe.exe> --file <mp4> --fps 30 --frames <n> [--tracks <n>]
//! ```

use recording_core::encode::VideoEncoderKind;
use recording_core::pipeline::{SyntheticConfig, recover_dir, run_synthetic};
use recording_core::time::Fps;
use recording_core::verify::{audio_clicks, video_facts};
use std::path::PathBuf;
use std::process::ExitCode;

struct Args(Vec<String>);

impl Args {
    fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .position(|a| a == name)
            .and_then(|i| self.0.get(i + 1))
            .map(String::as_str)
    }
    fn has(&self, name: &str) -> bool {
        self.0.iter().any(|a| a == name)
    }
    fn num<T: std::str::FromStr>(&self, name: &str, default: T) -> Result<T, String> {
        match self.get(name) {
            None => Ok(default),
            Some(v) => v
                .parse()
                .map_err(|_| format!("{name}: invalid number {v:?}")),
        }
    }
    fn path(&self, name: &str) -> Result<PathBuf, String> {
        self.get(name)
            .map(PathBuf::from)
            .ok_or_else(|| format!("{name} is required"))
    }
}

fn kind(a: &Args) -> Result<VideoEncoderKind, String> {
    match a.get("--encoder").unwrap_or("nvenc") {
        "nvenc" => Ok(VideoEncoderKind::Nvenc),
        "amf" => Ok(VideoEncoderKind::Amf),
        "openh264" => Ok(VideoEncoderKind::OpenH264),
        other => Err(format!("unknown encoder {other:?}")),
    }
}

fn record(a: &Args) -> Result<bool, String> {
    let (fps_n, seconds, cycles): (u32, u64, u32) = (
        a.num("--fps", 30)?,
        a.num("--seconds", 5)?,
        a.num("--cycles", 1)?,
    );
    let fps = Fps::new(fps_n, 1).map_err(|e| e.to_string())?;
    let out = a.path("--out")?;
    let mut all_ok = true;
    for cycle in 0..cycles {
        let dir = if cycles == 1 {
            out.clone()
        } else {
            out.join(format!("cycle-{cycle:03}"))
        };
        let cfg = SyntheticConfig {
            ffmpeg: a.path("--ffmpeg")?,
            out_dir: dir,
            session: format!("cli-{cycle}"),
            width: a.num("--width", 1280)?,
            height: a.num("--height", 720)?,
            fps,
            total_frames: seconds
                .checked_mul(u64::from(fps_n))
                .ok_or_else(|| "--seconds is too large".to_string())?,
            video_kbps: a.num("--kbps", 6000)?,
            encoder: kind(a)?,
            audio_tracks: a.num("--tracks", 2)?,
            sample_rate: 48_000,
            paced: a.has("--paced"),
            queue_capacity: a.num("--queue", 8)?,
            skip_frames: vec![],
            outage: None,
            lost_grace_ms: 1000,
            crash_after_frames: None,
            helper_dies_after_frames: None,
            encoder_stall_ms: 0,
            encoder_ready_ms: 0,
            audio_write_limit_bytes: None,
            hold_writer_until_source_done: false,
            audio_drift_correction: true,
            audio_placement_smoothing: true,
        };
        let r = run_synthetic(&cfg).map_err(|e| e.to_string())?;
        println!(
            "{{\"cycle\":{cycle},\"finalized\":{},\"state\":\"{:?}\",\"frames_expected\":{},\"frames_written\":{},\"frames_offered\":{},\"frames_dropped_in_queue\":{},\"frames_duplicated\":{},\"frames_skipped\":{},\"queue_high_water\":{},\"encoder_exit\":{},\"mux_exit\":{},\"final_bytes\":{},\"wall_ms\":{},\"fault\":{}}}",
            r.finalized,
            r.final_state,
            r.frames_expected,
            r.frames_written,
            r.frames_offered,
            r.frames_dropped_in_queue,
            r.frames_duplicated,
            r.frames_skipped,
            r.queue.high_water,
            r.encoder_exit.map_or("null".into(), |c| c.to_string()),
            r.mux_exit.map_or("null".into(), |c| c.to_string()),
            r.final_bytes,
            r.wall_ms,
            r.fault
                .as_ref()
                .map_or("null".into(), |f| format!("{:?}", f)),
        );
        all_ok &= r.finalized && r.fault.is_none();
    }
    Ok(all_ok)
}

fn verify(a: &Args) -> Result<bool, String> {
    let (ffmpeg, ffprobe, file) = (a.path("--ffmpeg")?, a.path("--ffprobe")?, a.path("--file")?);
    let fps: u32 = a.num("--fps", 30)?;
    let frames: usize = a.num("--frames", 0)?;
    let tracks: usize = a.num("--tracks", 0)?;
    let v = video_facts(&ffmpeg, &ffprobe, &file).map_err(|e| e.to_string())?;
    let unreadable = v.indices.iter().filter(|i| i.is_none()).count();
    let mut backwards = 0usize;
    let mut repeats = 0usize;
    let mut gaps = 0usize;
    let mut prev: Option<u32> = None;
    for i in v.indices.iter().flatten() {
        if let Some(p) = prev {
            match i.cmp(&p) {
                std::cmp::Ordering::Less => backwards += 1,
                std::cmp::Ordering::Equal => repeats += 1,
                std::cmp::Ordering::Greater => gaps += usize::from(*i != p + 1),
            }
        }
        prev = Some(*i);
    }
    // an independent count of the distinct source pictures that reached the file (the pictures themselves carry their index)
    let distinct = v
        .indices
        .iter()
        .flatten()
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let last_index = v
        .indices
        .iter()
        .flatten()
        .max()
        .map_or(-1i64, |i| i64::from(*i));
    let clicks = audio_clicks(&ffmpeg, &ffprobe, &file, 48_000).map_err(|e| e.to_string())?;
    let mut worst_ms = 0.0f64;
    let mut matched = 0usize;
    let mut clicks_total = 0usize;
    for t in &clicks {
        for (k, onset) in t.iter().enumerate() {
            clicks_total += 1;
            let want = (k as u64 * u64::from(fps)) as u32;
            if let Some(pos) = v.indices.iter().position(|i| *i == Some(want))
                && let Some(p) = v.pts.get(pos)
            {
                matched += 1;
                worst_ms = worst_ms.max(((onset - p) * 1000.0).abs());
            }
        }
    }
    let ok = v.indices.len() == frames
        && unreadable == 0
        && backwards == 0
        && gaps == 0
        && clicks.len() == tracks
        && (tracks == 0 || clicks_total > 0)
        && matched == clicks_total
        && worst_ms <= 12.0;
    println!(
        "{{\"codec\":\"{}\",\"frames\":{},\"unreadable\":{unreadable},\"backwards\":{backwards},\"repeats\":{repeats},\"gaps\":{gaps},\"distinct\":{distinct},\"last_index\":{last_index},\"audio_tracks\":{},\"clicks\":{clicks_total},\"clicks_matched\":{matched},\"worst_av_offset_ms\":{worst_ms:.3},\"ok\":{ok}}}",
        v.codec,
        v.indices.len(),
        clicks.len(),
    );
    Ok(ok)
}

fn recover(a: &Args) -> Result<bool, String> {
    let (out, exit) = recover_dir(
        &a.path("--ffmpeg")?,
        &a.path("--dir")?,
        a.num("--tracks", 2)?,
        48_000,
    )
    .map_err(|e| e.to_string())?;
    println!(
        "{{\"recovered\":\"{}\",\"exit\":{}}}",
        out.display().to_string().replace('\\', "/"),
        exit.map_or("null".into(), |c| c.to_string())
    );
    Ok(exit == Some(0))
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let (cmd, rest) = match argv.split_first() {
        Some((c, r)) => (c.clone(), Args(r.to_vec())),
        None => {
            eprintln!("usage: mf-rec-synth record|verify ... (see the header of the source file)");
            return ExitCode::from(2);
        }
    };
    let r = match cmd.as_str() {
        "record" => record(&rest),
        "verify" => verify(&rest),
        "recover" => recover(&rest),
        _ => Err(format!("unknown command {cmd:?}")),
    };
    match r {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
