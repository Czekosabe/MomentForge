//! The independent check of a finished recording (Task 029, order §6/§8): every audio track and the video are DECODED FROM THE FILE by FFmpeg and measured
//! here, with no code of the recorder (no counters, no placement, no container time stamps taken on trust).
//!
//! * Role levels: the carriers of the generator roles (A 500 Hz, B 1370 Hz, C 3110 Hz, K 830 Hz) are measured in every 100 ms window of every track with
//!   a Hann-windowed Goertzel filter (amplitude in dBFS of a sine; a full-scale sine reads 0 dBFS). A noise reference frequency (2330 Hz, used by no role)
//!   is measured the same way. Windows within 150 ms of a click are excluded from the foreign-signal measurement (a click is broadband).
//! * Clicks (A/V marker, 6 kHz): a 2 ms Hann Goertzel every 0.5 ms; an onset is the first window at least 6 dB above half of the click level after
//!   200 ms without one (window centre = the moment the burst reaches half amplitude, about its start).
//! * Channels (Task 030, L-237): every track is decoded with BOTH channels and each channel is measured on its own; the level of a role in a window
//!   is the HIGHER of the two channels. The mono downmix of Task 029 (`-ac 1` = 0.707 (L + R)) read an identical-channel tone 3.01 dB too high and
//!   would cancel a signal that is in opposite phase in the two channels (a forbidden signal could hide); per-channel measurement reads the absolute
//!   level of each channel and sees a signal in either channel. Clicks are found in each channel (union).
//! * Video flashes: the decoded pictures are reduced to 16 x 9 grey; a flash onset is the first picture brighter than the midpoint of the darkest and the
//!   brightest picture after a dark one. Its time is index / fps (the recorder writes a fixed rate; the precision is one picture).

use std::path::Path;
use std::process::{Command, Stdio};

pub const ROLE_HZ: [(&str, f64); 4] = [("A", 500.0), ("B", 1370.0), ("C", 3110.0), ("K", 830.0)];
pub const NOISE_HZ: f64 = 2330.0;
pub const CLICK_HZ: f64 = 6000.0;
const RATE: f64 = 48_000.0;
pub const WIN: usize = 4800;

/// Amplitude (dBFS) of the component at `hz` in `x` (Hann window, Goertzel).
#[must_use]
pub fn level_dbfs(x: &[f32], hz: f64) -> f64 {
    let n = x.len();
    if n < 2 {
        return -200.0;
    }
    let w = 2.0 * std::f64::consts::PI * hz / RATE;
    let coeff = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    let mut gain = 0.0f64;
    for (i, v) in x.iter().enumerate() {
        let hann = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos();
        gain += hann;
        let s0 = f64::from(*v) * hann + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let re = s1 - s2 * w.cos();
    let im = s2 * w.sin();
    let mag = (re * re + im * im).sqrt();
    let amp = 2.0 * mag / gain;
    20.0 * amp.max(1e-10).log10()
}

/// Decodes audio track `index` of `file` to its two channels, f32 at 48 kHz (a mono track is decoded to two identical channels).
pub fn decode_track_stereo(
    ffmpeg: &Path,
    file: &Path,
    index: usize,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    let v = decode_raw(ffmpeg, file, index)?;
    let l = v.iter().step_by(2).copied().collect();
    let r = v.iter().skip(1).step_by(2).copied().collect();
    Ok((l, r))
}

fn decode_raw(ffmpeg: &Path, file: &Path, index: usize) -> Result<Vec<f32>, String> {
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
        .arg(file)
        .args([
            "-map",
            &format!("0:a:{index}"),
            "-ac",
            "2",
            "-ar",
            "48000",
            "-f",
            "f32le",
            "-",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "decoding audio track {index} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect())
}

/// Decodes the video of `file` to 16 x 9 grey pictures and returns the mean brightness of each.
pub fn decode_video_brightness(ffmpeg: &Path, file: &Path) -> Result<Vec<f64>, String> {
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
        .arg(file)
        .args([
            "-map",
            "0:v:0",
            "-vf",
            "scale=16:9,format=gray",
            "-f",
            "rawvideo",
            "-",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "decoding the video failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out
        .stdout
        .as_chunks::<144>()
        .0
        .iter()
        .map(|p| p.iter().map(|b| f64::from(*b)).sum::<f64>() / 144.0)
        .collect())
}

/// The number of audio streams of `file` (ffprobe).
pub fn audio_stream_count(ffprobe: &Path, file: &Path) -> Result<usize, String> {
    let out = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "a",
            "-show_entries",
            "stream=index",
            "-of",
            "csv=p=0",
        ])
        .arg(file)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffprobe: {e}"))?;
    if !out.status.success() {
        return Err("ffprobe failed".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count())
}

/// Click onsets (seconds from the start of the track).
#[must_use]
pub fn click_onsets(x: &[f32]) -> Vec<f64> {
    const W: usize = 96;
    const STEP: usize = 24;
    let mut levels = Vec::new();
    let mut i = 0;
    while i + W <= x.len() {
        levels.push(level_dbfs(&x[i..i + W], CLICK_HZ));
        i += STEP;
    }
    // the click plateau: the loudest windows; the onset threshold is 6 dB below it (half amplitude)
    let mut sorted = levels.clone();
    sorted.sort_by(f64::total_cmp);
    let plateau = sorted
        .get(sorted.len().saturating_sub(1 + sorted.len() / 200))
        .copied()
        .unwrap_or(-200.0);
    if plateau < -50.0 {
        return Vec::new();
    }
    let thr = plateau - 6.0;
    let mut out = Vec::new();
    let mut last: Option<usize> = None;
    for (k, l) in levels.iter().enumerate() {
        if *l >= thr && last.is_none_or(|p| (k - p) * STEP > 9_600) {
            out.push((k * STEP + W / 2) as f64 / RATE);
        }
        if *l >= thr {
            last = Some(k);
        }
    }
    out
}

/// Flash onsets (seconds), from the brightness of each picture at `fps`.
#[must_use]
pub fn flash_onsets(brightness: &[f64], fps: f64) -> Vec<f64> {
    let (lo, hi) = brightness
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    if brightness.is_empty() || hi - lo < 50.0 {
        return Vec::new();
    }
    let mid = (lo + hi) / 2.0;
    let mut out = Vec::new();
    for k in 1..brightness.len() {
        if brightness[k] >= mid && brightness[k - 1] < mid {
            out.push(k as f64 / fps);
        }
    }
    out
}

/// Levels of one track.
#[derive(Debug, Clone, Default)]
pub struct TrackLevels {
    pub seconds: f64,
    /// For every role: (median level over all windows, the highest level over the windows used for foreign signals) in dBFS.
    pub roles: Vec<(String, f64, f64)>,
    /// Per 100 ms window: the level of every role (same order as [`ROLE_HZ`]).
    pub windows: Vec<[f64; 4]>,
    pub noise_median: f64,
    pub noise_max: f64,
    pub clicks: Vec<f64>,
    /// Windows excluded from the foreign-signal measurement (near a click).
    pub excluded_windows: usize,
    /// Per window: usable for the foreign-signal measurement (not near a click).
    pub usable: Vec<bool>,
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Measures one decoded two-channel track (Task 030, L-237): each channel on its own; per window and role the higher channel; clicks of both channels.
#[must_use]
pub fn measure_stereo(l: &[f32], r: &[f32]) -> TrackLevels {
    let (a, b) = (measure(l), measure(r));
    let windows: Vec<[f64; 4]> = a
        .windows
        .iter()
        .zip(&b.windows)
        .map(|(x, y)| std::array::from_fn(|k| x[k].max(y[k])))
        .collect();
    let mut clicks = a.clicks.clone();
    for c in &b.clicks {
        if !a.clicks.iter().any(|x| (x - c).abs() < 0.1) {
            clicks.push(*c);
        }
    }
    clicks.sort_by(f64::total_cmp);
    let usable: Vec<bool> = windows
        .iter()
        .enumerate()
        .map(|(k, _)| {
            let (t0, t1) = (k as f64 * 0.1, (k + 1) as f64 * 0.1);
            !clicks.iter().any(|c| *c > t0 - 0.15 && *c < t1 + 0.15)
        })
        .collect();
    let roles = ROLE_HZ
        .iter()
        .enumerate()
        .map(|(k, (name, _))| {
            let mut all: Vec<f64> = windows.iter().map(|w| w[k]).collect();
            let max_used = windows
                .iter()
                .zip(&usable)
                .filter(|(_, u)| **u)
                .map(|(w, _)| w[k])
                .fold(-200.0f64, f64::max);
            ((*name).to_string(), median(&mut all), max_used)
        })
        .collect();
    TrackLevels {
        seconds: a.seconds.min(b.seconds),
        roles,
        excluded_windows: usable.iter().filter(|u| !**u).count(),
        usable,
        windows,
        noise_median: a.noise_median.max(b.noise_median),
        noise_max: a.noise_max.max(b.noise_max),
        clicks,
    }
}

/// Measures one decoded channel.
#[must_use]
pub fn measure(x: &[f32]) -> TrackLevels {
    let clicks = click_onsets(x);
    let mut windows = Vec::new();
    let mut noise = Vec::new();
    let mut usable = Vec::new();
    let mut k = 0;
    while (k + 1) * WIN <= x.len() {
        let w = &x[k * WIN..(k + 1) * WIN];
        let lv = [
            level_dbfs(w, ROLE_HZ[0].1),
            level_dbfs(w, ROLE_HZ[1].1),
            level_dbfs(w, ROLE_HZ[2].1),
            level_dbfs(w, ROLE_HZ[3].1),
        ];
        let (t0, t1) = (k as f64 * 0.1, (k + 1) as f64 * 0.1);
        let near_click = clicks.iter().any(|c| *c > t0 - 0.15 && *c < t1 + 0.15);
        usable.push(!near_click);
        noise.push(level_dbfs(w, NOISE_HZ));
        windows.push(lv);
        k += 1;
    }
    let roles = ROLE_HZ
        .iter()
        .enumerate()
        .map(|(r, (name, _))| {
            let mut all: Vec<f64> = windows.iter().map(|w| w[r]).collect();
            let max_used = windows
                .iter()
                .zip(&usable)
                .filter(|(_, u)| **u)
                .map(|(w, _)| w[r])
                .fold(-200.0f64, f64::max);
            ((*name).to_string(), median(&mut all), max_used)
        })
        .collect();
    let noise_max = noise.iter().copied().fold(-200.0f64, f64::max);
    TrackLevels {
        seconds: x.len() as f64 / RATE,
        roles,
        excluded_windows: usable.iter().filter(|u| !**u).count(),
        usable,
        windows,
        noise_median: median(&mut noise),
        noise_max,
        clicks,
    }
}

/// A/V offsets: for every flash, the nearest click within 0.5 s; `audio - video` in milliseconds, with the time of the flash.
#[must_use]
pub fn av_offsets(clicks: &[f64], flashes: &[f64]) -> Vec<(f64, f64)> {
    flashes
        .iter()
        .filter_map(|f| {
            clicks
                .iter()
                .map(|c| c - f)
                .filter(|d| d.abs() < 0.5)
                .min_by(|a, b| a.abs().total_cmp(&b.abs()))
                .map(|d| (*f, d * 1000.0))
        })
        .collect()
}

/// Least-squares slope of `y` over `x` (units of y per unit of x).
#[must_use]
pub fn slope(points: &[(f64, f64)]) -> Option<f64> {
    let n = points.len() as f64;
    if points.len() < 2 {
        return None;
    }
    let (sx, sy) = points
        .iter()
        .fold((0.0, 0.0), |(a, b), (x, y)| (a + x, b + y));
    let (sxx, sxy) = points
        .iter()
        .fold((0.0, 0.0), |(a, b), (x, y)| (a + x * x, b + x * y));
    let d = n * sxx - sx * sx;
    (d.abs() > 1e-12).then(|| (n * sxy - sx * sy) / d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, db: f64, secs: f64) -> Vec<f32> {
        let a = 10f64.powf(db / 20.0);
        (0..(secs * RATE) as usize)
            .map(|i| (a * (2.0 * std::f64::consts::PI * hz * i as f64 / RATE).sin()) as f32)
            .collect()
    }

    fn add(a: &[f32], b: &[f32], k: f32) -> Vec<f32> {
        a.iter().zip(b).map(|(x, y)| x + k * y).collect()
    }

    /// The old method (Task 029): the mono downmix `-ac 1` of FFmpeg, 0.707 (L + R) - kept here only to show what it got wrong.
    fn mono_downmix(l: &[f32], r: &[f32]) -> Vec<f32> {
        l.iter()
            .zip(r)
            .map(|(x, y)| std::f32::consts::FRAC_1_SQRT_2 * (x + y))
            .collect()
    }

    #[test]
    fn per_channel_measurement_reads_absolute_levels_where_the_mono_downmix_read_3_db_too_high_l237()
     {
        // identical channels (a mono source, or a stereo source playing the same signal) at known amplitudes
        for db in [-24.0, -30.0, -40.0, -60.0] {
            let x = sine(500.0, db, 1.0);
            let m = measure_stereo(&x, &x);
            assert!((m.roles[0].1 - db).abs() < 0.1, "{db}: {:?}", m.roles[0]);
            let old = measure(&mono_downmix(&x, &x));
            assert!(
                (old.roles[0].1 - db - 3.01).abs() < 0.1,
                "the defect L-237 reproduced: {:?}",
                old.roles[0]
            );
        }
        // a tone in one channel only reads its own level (the downmix read it 3 dB low)
        let x = sine(500.0, -30.0, 1.0);
        let z = vec![0.0f32; x.len()];
        let m = measure_stereo(&x, &z);
        assert!((m.roles[0].1 + 30.0).abs() < 0.1, "{:?}", m.roles[0]);
        assert!((measure(&mono_downmix(&x, &z)).roles[0].1 + 33.01).abs() < 0.1);
    }

    #[test]
    fn different_channels_are_both_measured_at_their_own_levels() {
        let l = sine(500.0, -30.0, 1.0);
        let r = sine(1370.0, -40.0, 1.0);
        let m = measure_stereo(&l, &r);
        assert!((m.roles[0].1 + 30.0).abs() < 0.1, "{:?}", m.roles[0]);
        assert!((m.roles[1].1 + 40.0).abs() < 0.1, "{:?}", m.roles[1]);
        // the other roles: nothing
        assert!(
            m.roles[2].2 < -110.0 && m.roles[3].2 < -110.0,
            "{:?}",
            m.roles
        );
    }

    #[test]
    fn a_forbidden_signal_in_opposite_phase_or_as_low_crosstalk_is_detected_per_channel() {
        let a = sine(500.0, -30.0, 2.0);
        let c = sine(3110.0, -80.0, 2.0);
        // the forbidden role C injected in opposite phase: L = A + C, R = A - C. The downmix cancels it completely; per channel it is found.
        let (l, r) = (add(&a, &c, 1.0), add(&a, &c, -1.0));
        let m = measure_stereo(&l, &r);
        assert!((m.roles[2].2 + 80.0).abs() < 0.3, "{:?}", m.roles[2]);
        let old = measure(&mono_downmix(&l, &r));
        assert!(
            old.roles[2].2 < -110.0,
            "the downmix hides it: {:?}",
            old.roles[2]
        );
        // the absence rule of the driver (foreign role at least 60 dB below the reference) flags it: -80 > -30 - 60
        assert!(m.roles[2].2 > m.roles[0].1 - 60.0);
        // crosstalk below the rule (-95 dBFS = 65 dB below) is measured but not flagged
        let quiet = sine(3110.0, -95.0, 2.0);
        let m = measure_stereo(&add(&a, &quiet, 1.0), &a);
        assert!(
            m.roles[2].2 < m.roles[0].1 - 60.0 && m.roles[2].2 > -100.0,
            "{:?}",
            m.roles[2]
        );
    }

    #[test]
    fn the_level_of_a_sine_is_its_amplitude_and_other_roles_read_far_below_it() {
        let x = sine(500.0, -30.0, 1.0);
        let m = measure(&x);
        let a = &m.roles[0];
        assert!((a.1 + 30.0).abs() < 0.2, "{a:?}");
        for r in &m.roles[1..] {
            assert!(r.2 < -110.0, "{r:?}");
        }
        assert!(m.noise_max < -110.0);
        assert!(m.clicks.is_empty());
    }

    #[test]
    fn a_click_onset_is_found_within_a_millisecond_and_its_windows_are_excluded() {
        let mut x = sine(500.0, -30.0, 3.0);
        let a = 10f64.powf(-26.0 / 20.0);
        for start in [0.75f64, 1.75, 2.25] {
            let s0 = (start * RATE) as usize;
            for i in 0..(0.03 * RATE) as usize {
                x[s0 + i] +=
                    (a * (2.0 * std::f64::consts::PI * CLICK_HZ * i as f64 / RATE).sin()) as f32;
            }
        }
        let c = click_onsets(&x);
        assert_eq!(c.len(), 3, "{c:?}");
        for (got, want) in c.iter().zip([0.75, 1.75, 2.25]) {
            assert!((got - want).abs() < 0.001, "{got} vs {want}");
        }
        let m = measure(&x);
        assert!(m.excluded_windows >= 9);
    }

    #[test]
    fn flashes_and_offsets() {
        let mut b = vec![10.0; 120];
        for k in [30usize, 31, 32, 90, 91, 92] {
            b[k] = 240.0;
        }
        let f = flash_onsets(&b, 30.0);
        assert_eq!(f, vec![1.0, 3.0]);
        let o = av_offsets(&[1.02, 2.99], &f);
        assert_eq!(o.len(), 2);
        assert!((o[0].1 - 20.0).abs() < 1e-6 && (o[1].1 + 10.0).abs() < 1e-6);
        assert!((slope(&[(0.0, 1.0), (1.0, 3.0), (2.0, 5.0)]).expect("slope") - 2.0).abs() < 1e-9);
    }
}
