//! Independent verification of finished clips by DECODING them (not by trusting the muxer's bookkeeping): the frame number and the marker of every decoded
//! picture are read back from the cell bands that `synth` draws.

use crate::synth::{
    BAND, CELL, FRAME_BITS, MARKER_BITS, PatternVersion, V1_FRAME_BITS, decode_frame_word,
};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRead {
    /// The ABSOLUTE frame number, `None` when the picture is not a numbered picture (the inverted band does not match or, in v2, the CRC does not).
    pub index: Option<u32>,
    /// The session id of the picture (v2 only; always `None` for v1 proofs).
    pub session: Option<u8>,
    pub marker: Option<u32>,
}

fn read_band(luma: &[u8], stride: usize, row0: usize, bits: usize) -> Option<u32> {
    read_band_wide(luma, stride, row0, bits).map(|v| v as u32)
}

fn read_band_wide(luma: &[u8], stride: usize, row0: usize, bits: usize) -> Option<u64> {
    let mut v = 0u64;
    for i in 0..bits {
        let x = i * CELL + CELL / 2;
        let top = luma[(row0 + BAND / 2) * stride + x] >= 128;
        let bottom = luma[(row0 + BAND + BAND / 2) * stride + x] >= 128;
        if top == bottom {
            return None;
        }
        v = (v << 1) | u64::from(top);
    }
    Some(v)
}

/// Reads the frame word of the band at `row0` for the given pattern version: `(number, session)`.
fn read_frame(luma: &[u8], stride: usize, version: PatternVersion) -> (Option<u32>, Option<u8>) {
    match version {
        PatternVersion::V1 => (read_band(luma, stride, 0, V1_FRAME_BITS), None),
        PatternVersion::V2 => {
            match read_band_wide(luma, stride, 0, FRAME_BITS).and_then(decode_frame_word) {
                Some((n, s)) => (Some(n), Some(s)),
                None => (None, None),
            }
        }
    }
}

/// Reads the frame number, session and marker straight from an uncompressed BGRA picture (the generator's own output; no encoder involved).
#[must_use]
pub fn read_picture_bgra(bgra: &[u8], width: usize, version: PatternVersion) -> FrameRead {
    let w = match version {
        PatternVersion::V1 => V1_FRAME_BITS,
        PatternVersion::V2 => FRAME_BITS,
    }
    .max(MARKER_BITS)
        * CELL;
    let h = 4 * BAND;
    let mut luma = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            luma[y * w + x] = bgra[(y * width + x) * 4];
        }
    }
    let (index, session) = read_frame(&luma, w, version);
    FrameRead {
        index,
        session,
        marker: read_band(&luma, w, 2 * BAND, MARKER_BITS),
    }
}

/// Decodes every picture of the first video stream and reads its frame number and marker. Every decoded picture is returned (no frame is dropped or
/// repeated by the reader: `-fps_mode passthrough`).
pub fn read_frames(
    ffmpeg: &Path,
    clip: &Path,
    call_log: Option<&Path>,
) -> Result<Vec<FrameRead>, String> {
    read_frames_with(ffmpeg, clip, call_log, PatternVersion::V2)
}

/// [`read_frames`] for an explicit pattern generation (v1 for proofs recorded before Task 052).
pub fn read_frames_with(
    ffmpeg: &Path,
    clip: &Path,
    call_log: Option<&Path>,
    version: PatternVersion,
) -> Result<Vec<FrameRead>, String> {
    if let Some(p) = call_log
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
    {
        let _ =
            std::io::Write::write_all(&mut f, b"{\"engine_call\":0,\"tag\":\"verify-decode\"}\n");
    }
    let w = match version {
        PatternVersion::V1 => V1_FRAME_BITS,
        PatternVersion::V2 => FRAME_BITS,
    }
    .max(MARKER_BITS)
        * CELL;
    let h = 4 * BAND;
    let mut child = Command::new(ffmpeg)
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(clip)
        .args(["-map", "0:v:0", "-fps_mode", "passthrough", "-vf"])
        .arg(format!("crop={w}:{h}:0:0,format=gray"))
        .args(["-f", "rawvideo", "-pix_fmt", "gray", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| format!("decoder: {e}"))?;
    let mut out = child.stdout.take().ok_or("no decoder output")?;
    let mut frames = Vec::new();
    let mut buf = vec![0u8; w * h];
    loop {
        let mut got = 0;
        while got < buf.len() {
            match out.read(&mut buf[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) => return Err(format!("decoder read: {e}")),
            }
        }
        if got < buf.len() {
            break;
        }
        let (index, session) = read_frame(&buf, w, version);
        frames.push(FrameRead {
            index,
            session,
            marker: read_band(&buf, w, 2 * BAND, MARKER_BITS),
        });
    }
    let status = child.wait().map_err(|e| format!("decoder wait: {e}"))?;
    if status.success() {
        Ok(frames)
    } else {
        Err("the decoder reported an error".into())
    }
}

/// Summary of a decoded sequence against an expected contiguous range of frame numbers `[first, last]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequenceCheck {
    pub frames: usize,
    pub first: Option<u32>,
    pub last: Option<u32>,
    pub unreadable: usize,
    pub gaps: usize,
    pub repeats: usize,
    pub out_of_order: usize,
}

#[must_use]
pub fn check_sequence(frames: &[FrameRead]) -> SequenceCheck {
    let mut c = SequenceCheck {
        frames: frames.len(),
        first: None,
        last: None,
        unreadable: 0,
        gaps: 0,
        repeats: 0,
        out_of_order: 0,
    };
    let mut prev: Option<u32> = None;
    for f in frames {
        let Some(i) = f.index else {
            c.unreadable += 1;
            continue;
        };
        c.first.get_or_insert(i);
        c.last = Some(i);
        if let Some(p) = prev {
            match i.cmp(&(p + 1)) {
                std::cmp::Ordering::Equal => {}
                std::cmp::Ordering::Greater => c.gaps += 1,
                std::cmp::Ordering::Less if i == p => c.repeats += 1,
                std::cmp::Ordering::Less => c.out_of_order += 1,
            }
        }
        prev = Some(i);
    }
    c
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------------
// Audio: the independent time reference of the synthetic source. Every track has its own 20 ms burst in a fixed window of every 100 ms period; the frequency of
// a burst names its period (mod 40), so the true time of any piece of audio is known from the audio itself.
// ---------------------------------------------------------------------------------------------------------------------------------------------------------

/// Decoded audio of every track of a clip: mono (the generator duplicates a mono signal), 48 kHz, `s16`.
pub fn decode_audio(
    ffmpeg: &Path,
    clip: &Path,
    tracks: usize,
    dir: &Path,
    ignore_editlist: bool,
    call_log: Option<&Path>,
) -> Result<Vec<Vec<i16>>, String> {
    if tracks == 0 {
        return Ok(Vec::new());
    }
    if let Some(p) = call_log
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
    {
        let _ =
            std::io::Write::write_all(&mut f, b"{\"engine_call\":0,\"tag\":\"verify-audio\"}\n");
    }
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-v", "error", "-nostdin"]);
    if ignore_editlist {
        cmd.args(["-ignore_editlist", "1"]);
    }
    cmd.arg("-i").arg(clip);
    let mut files = Vec::new();
    for i in 0..tracks {
        let f = dir.join(format!("audio-{i}-{}.pcm", u8::from(ignore_editlist)));
        cmd.args(["-map".to_string(), format!("0:a:{i}")])
            .args(["-ac", "1", "-ar", "48000", "-f", "s16le", "-y"])
            .arg(&f);
        files.push(f);
    }
    let status = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .status()
        .map_err(|e| format!("audio decoder: {e}"))?;
    if !status.success() {
        return Err("the audio decoder reported an error".into());
    }
    let mut out = Vec::new();
    for f in files {
        let b = std::fs::read(&f).map_err(|e| format!("audio read: {e}"))?;
        let _ = std::fs::remove_file(&f);
        out.push(
            b.as_chunks::<2>()
                .0
                .iter()
                .map(|c| i16::from_le_bytes(*c))
                .collect(),
        );
    }
    Ok(out)
}

/// One detected burst: where it starts (sample index in the decoded track) and its period (mod 40) read from its frequency.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BurstRead {
    pub start: usize,
    pub len: usize,
    pub period_mod: Option<u32>,
}

/// Finds the bursts of one track (threshold 25 % of the burst amplitude, a burst ends after 2 ms below it).
#[must_use]
pub fn find_bursts(pcm: &[i16]) -> Vec<BurstRead> {
    const TH: i32 = 4_800;
    const GAP: usize = 96;
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < pcm.len() {
        if i32::from(pcm[i]).abs() < TH {
            i += 1;
            continue;
        }
        let start = i;
        let mut last = i;
        let mut j = i;
        while j < pcm.len() && j - last <= GAP {
            if i32::from(pcm[j]).abs() >= TH {
                last = j;
            }
            j += 1;
        }
        let len = last - start + 1;
        // the frequency from the zero crossings inside the burst
        let mut crossings = 0usize;
        for w in pcm[start..=last].windows(2) {
            if (w[0] < 0) != (w[1] < 0) {
                crossings += 1;
            }
        }
        let freq = crossings as f64 / 2.0 / (len as f64 / 48_000.0);
        let k = ((freq - 500.0) / 100.0).round();
        let period_mod =
            (len > 200 && (0.0..40.0).contains(&k) && ((freq - 500.0) / 100.0 - k).abs() < 0.3)
                .then_some(k as u32);
        out.push(BurstRead {
            start,
            len,
            period_mod,
        });
        i = last + 1;
    }
    out
}

/// What one audio track of a clip says about its own time.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackAudio {
    pub samples: usize,
    pub bursts: usize,
    /// Bursts cut by the start or the end of the clip (partial), not used for the offsets.
    pub edge_bursts: usize,
    /// Complete bursts whose period could not be identified, or that do not belong to this track's window.
    pub unidentified: usize,
    /// Periods between the first and the last identified burst that have no burst.
    pub missing: usize,
    pub first_period: Option<u64>,
    pub last_period: Option<u64>,
    /// Offset (samples) of the bursts from where the clip's own picture numbers say they must be: min, max, mean; and the drift over the clip (ms per minute).
    pub offset_min: Option<f64>,
    pub offset_max: Option<f64>,
    pub offset_mean: Option<f64>,
    pub drift_ms_per_min: Option<f64>,
    /// Largest `|x|` of the whole track (0 = silence).
    pub peak: i16,
    /// The first bursts (period, offset in samples) whose offset is more than 2 samples.
    pub outliers: Vec<(u64, f64, i64, i64, usize)>,
    /// Bursts cut by a boundary of the clip: (absolute true start sample, length). The last one ends where the audio was cut.
    pub partials: Vec<(i64, usize)>,
}

/// `true_start` is the first true sample of the clip's audio (session axis), obtained from the first PICTURE read back from the same clip
/// (`first picture * 800`), never from the engine's bookkeeping. `delay` is the number of leading decoded samples that are not part of the signal (0 when the
/// edit list was honoured, 1024 when it was ignored).
#[must_use]
pub fn analyse_track(pcm: &[i16], track: usize, true_start: u64, delay: usize) -> TrackAudio {
    let win = [0usize, 1584, 3168][track % 3];
    let bursts = find_bursts(pcm);
    let mut offsets: Vec<(f64, f64)> = Vec::new();
    let (mut edge, mut unidentified) = (0usize, 0usize);
    let mut periods: Vec<u64> = Vec::new();
    let mut partials: Vec<(i64, usize)> = Vec::new();
    let mut outliers: Vec<(u64, f64, i64, i64, usize)> = Vec::new();
    for b in &bursts {
        let start = b.start as i64 - delay as i64;
        if b.start < 200 || b.start + b.len + 200 > pcm.len() || start < 0 || b.len < 940 {
            edge += 1;
            partials.push((b.start as i64 - delay as i64 + true_start as i64, b.len));
            continue;
        }
        let Some(m) = b.period_mod else {
            unidentified += 1;
            continue;
        };
        // the absolute period nearest to where this burst should be, with the right residue mod 40
        let abs = start + true_start as i64 - win as i64;
        let p0 = (abs as f64 / 4800.0).round() as i64;
        let Some(p) = (p0 - 2..=p0 + 2).find(|p| p.rem_euclid(40) == i64::from(m)) else {
            unidentified += 1;
            continue;
        };
        let expected = p * 4800 + win as i64 - true_start as i64;
        if (start - expected).abs() > 2_400 {
            unidentified += 1;
            continue;
        }
        // the exact position: the correlation with the signal the generator makes for this period (its frequency and its phase on the absolute time axis)
        let freq = 500.0 + 100.0 * (p.rem_euclid(40)) as f64;
        let s0 = (p * 4800 + win as i64) as f64;
        let tmpl: Vec<f64> = (0..960)
            .map(|k| (2.0 * std::f64::consts::PI * freq * (s0 + k as f64) / 48_000.0).sin())
            .collect();
        // a high tone repeats every few samples (3.7 kHz: 13), so several lags score alike
        // the threshold (25 % of the amplitude) is crossed a little after the burst begins: asin(0.25) / (2 pi f) samples
        let bias = (0.25f64.asin() / (2.0 * std::f64::consts::PI * freq) * 48_000.0).round() as i64;
        let rough = start - bias - expected;
        let mut scores: Vec<(i64, f64)> = Vec::new();
        for lag in rough - 12..=rough + 12 {
            let at = expected + delay as i64 + lag;
            if at < 0 || at as usize + 960 > pcm.len() {
                continue;
            }
            let sc: f64 = pcm[at as usize..at as usize + 960]
                .iter()
                .zip(&tmpl)
                .map(|(a, b)| f64::from(*a) * b)
                .sum();
            scores.push((lag, sc));
        }
        let Some(&(l0, _)) = scores.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
            unidentified += 1;
            continue;
        };
        // the repetitions of the correlation peak are one tone period apart: move to the repetition nearest the threshold position, then refine locally
        let step = 48_000.0 / freq;
        let target = l0 + (((rough - l0) as f64 / step).round() * step).round() as i64;
        let Some(best) = scores
            .iter()
            .filter(|x| (x.0 - target).abs() <= 1)
            .max_by(|a, b| a.1.total_cmp(&b.1))
        else {
            unidentified += 1;
            continue;
        };
        let lag = best.0 as f64;
        if lag.abs() > 2.0 && outliers.len() < 8 {
            outliers.push((p as u64, lag, rough, l0, b.len));
        }
        offsets.push((lag, (expected + delay as i64) as f64 / 48_000.0));
        periods.push(p as u64);
    }
    let missing = match (periods.first(), periods.last()) {
        (Some(a), Some(b)) => (b - a + 1) as usize - periods.len().min((b - a + 1) as usize),
        _ => 0,
    };
    let n = offsets.len() as f64;
    let (mut omin, mut omax, mut osum) = (f64::MAX, f64::MIN, 0.0);
    for (o, _) in &offsets {
        omin = omin.min(*o);
        omax = omax.max(*o);
        osum += o;
    }
    // least-squares slope of the offset (ms) against time (minutes)
    let drift = (offsets.len() >= 3).then(|| {
        let xs: Vec<f64> = offsets.iter().map(|(_, t)| t / 60.0).collect();
        let ys: Vec<f64> = offsets.iter().map(|(o, _)| o / 48.0).collect();
        let (mx, my) = (xs.iter().sum::<f64>() / n, ys.iter().sum::<f64>() / n);
        let num: f64 = xs.iter().zip(&ys).map(|(x, y)| (x - mx) * (y - my)).sum();
        let den: f64 = xs.iter().map(|x| (x - mx) * (x - mx)).sum();
        if den == 0.0 { 0.0 } else { num / den }
    });
    TrackAudio {
        samples: pcm.len(),
        bursts: bursts.len(),
        edge_bursts: edge,
        unidentified,
        missing,
        first_period: periods.first().copied(),
        last_period: periods.last().copied(),
        offset_min: (!offsets.is_empty()).then_some(omin),
        offset_max: (!offsets.is_empty()).then_some(omax),
        offset_mean: (!offsets.is_empty()).then(|| osum / n),
        drift_ms_per_min: drift,
        peak: pcm.iter().map(|v| v.saturating_abs()).max().unwrap_or(0),
        outliers,
        partials,
    }
}

/// `(codec type, start_time, duration)` of every stream of a finished file (one ffprobe call).
pub fn container_times(
    ffprobe: &Path,
    clip: &Path,
    call_log: Option<&Path>,
) -> Result<Vec<(String, f64, f64)>, String> {
    if let Some(p) = call_log
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
    {
        let _ =
            std::io::Write::write_all(&mut f, b"{\"engine_call\":0,\"tag\":\"verify-times\"}\n");
    }
    let out = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,start_time,duration",
            "-of",
            "csv=p=0",
        ])
        .arg(clip)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffprobe: {e}"))?;
    if !out.status.success() {
        return Err("ffprobe failed".into());
    }
    let mut v = Vec::new();
    for l in String::from_utf8_lossy(&out.stdout).lines() {
        let mut it = l.trim().split(',');
        // csv order of the requested entries is codec_type,start_time,duration
        let (Some(t), Some(s), Some(d)) = (it.next(), it.next(), it.next()) else {
            return Err(format!("ffprobe line not understood: {l}"));
        };
        // a stream whose times are unknown is an error, never a stream that silently is not checked
        let (Ok(s), Ok(d)) = (s.parse::<f64>(), d.parse::<f64>()) else {
            return Err(format!("ffprobe times not numeric: {l}"));
        };
        v.push((t.to_string(), s, d));
    }
    Ok(v)
}

#[cfg(test)]
mod audio_tests {
    use super::*;

    /// The generator's formula, written again here (the instrument is checked against known input).
    fn make(track: usize, from: u64, count: usize, silenced: bool) -> Vec<i16> {
        let (a, b) = [(0.0, 0.020), (0.033, 0.053), (0.066, 0.086)][track % 3];
        (from..from + count as u64)
            .map(|s| {
                let period = s / 4800;
                let within = (s % 4800) as f64 / 48_000.0;
                if !silenced && within >= a && within < b {
                    let f = 500.0 + 100.0 * (period % 40) as f64;
                    (0.6 * (2.0 * std::f64::consts::PI * f * (s as f64 / 48_000.0)).sin()
                        * 32_000.0) as i16
                } else {
                    0
                }
            })
            .collect()
    }

    #[test]
    fn a_clean_track_has_zero_offset_no_missing_period_and_no_drift() {
        let start = 120_000u64; // the first picture is 150
        let pcm = make(1, start, 192_000, false);
        let r = analyse_track(&pcm, 1, start, 0);
        assert_eq!(r.unidentified, 0, "{r:?}");
        assert_eq!(r.missing, 0, "{r:?}");
        assert_eq!(r.offset_min, Some(0.0));
        assert_eq!(r.offset_max, Some(0.0));
        assert!(r.drift_ms_per_min.expect("drift").abs() < 1e-6);
        assert_eq!(r.first_period.map(|p| p % 40), Some((start / 4800) % 40));
    }

    #[test]
    fn a_high_tone_that_repeats_every_thirteen_samples_is_not_mistaken_for_a_shift() {
        // periods 32 mod 40 carry 3.7 kHz: the correlation repeats every ~13 samples, the threshold position decides
        let start = 4800u64 * 2_592; // the clip begins at the start of period 2592 (32 mod 40)
        let mut pcm = make(1, start, 24_000, false);
        // noise of the codec's size
        let mut x = 12345u32;
        for v in &mut pcm {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *v = v.saturating_add(((x >> 24) as i16 - 128) * 4);
        }
        let r = analyse_track(&pcm, 1, start, 0);
        assert!(r.bursts >= 4 && r.unidentified == 0, "{r:?}");
        assert_eq!(
            (r.offset_min, r.offset_max),
            (Some(0.0), Some(0.0)),
            "{r:?}"
        );
        // really 13 samples late: it is read as 13, not as 0
        let mut late = vec![0i16; 13];
        late.extend(make(1, start, 24_000 - 13, false));
        let r = analyse_track(&late, 1, start, 0);
        assert_eq!(
            (r.offset_min, r.offset_max),
            (Some(13.0), Some(13.0)),
            "{r:?}"
        );
    }

    #[test]
    fn a_shift_a_missing_burst_and_a_wrong_track_are_detected() {
        let start = 120_000u64;
        // the audio starts 100 samples late: every burst is +100 samples away from where the pictures say
        let mut late = vec![0i16; 100];
        late.extend(make(0, start, 192_000 - 100, false));
        let r = analyse_track(&late, 0, start, 0);
        assert_eq!(
            (r.offset_min, r.offset_max),
            (Some(100.0), Some(100.0)),
            "{r:?}"
        );
        // the same signal with the codec delay declared is back at zero
        let mut delayed = vec![0i16; 1024];
        delayed.extend(make(0, start, 192_000, false));
        let r = analyse_track(&delayed, 0, start, 1024);
        assert_eq!((r.offset_min, r.offset_max), (Some(0.0), Some(0.0)));
        // a burst removed in the middle
        let mut holey = make(2, start, 192_000, false);
        for v in &mut holey[96_000 + 3_168..96_000 + 3_168 + 960] {
            *v = 0;
        }
        let r = analyse_track(&holey, 2, start, 0);
        assert_eq!(r.missing, 1, "{r:?}");
        // track 1's signal read as track 0: nothing matches
        let r = analyse_track(&make(1, start, 192_000, false), 0, start, 0);
        assert!(
            r.offset_min.is_none_or(|o| o.abs() > 1000.0) || r.unidentified > 0,
            "{r:?}"
        );
        // silence
        let r = analyse_track(&make(0, start, 48_000, true), 0, start, 0);
        assert_eq!((r.bursts, r.peak), (0, 0));
    }
}

/// The largest `|x|` of a track OUTSIDE its own burst window (with a guard of 150 samples each side): another track's signal leaking in would show here.
#[must_use]
pub fn off_window_peak(pcm: &[i16], track: usize, true_start: u64) -> i16 {
    let win = [0u64, 1584, 3168][track % 3];
    let mut peak = 0i16;
    for (i, v) in pcm.iter().enumerate() {
        let within = (true_start + i as u64) % 4800;
        let inside = within + 150 >= win && within < win + 960 + 150;
        // wrap-around guard at the period boundary
        let inside = inside || (win == 0 && within + 150 >= 4800);
        if !inside {
            peak = peak.max(v.saturating_abs());
        }
    }
    peak
}

#[cfg(test)]
mod leak_tests {
    use super::*;

    #[test]
    fn a_signal_in_the_window_of_another_track_is_a_leak() {
        // 4800 samples of silence with a burst in the window of track 1 (1584..2544), read as track 0 (window 0..960)
        let mut pcm = vec![0i16; 4800];
        for v in &mut pcm[1584..2544] {
            *v = 10_000;
        }
        assert_eq!(off_window_peak(&pcm, 1, 0), 0, "own window: no leak");
        assert_eq!(off_window_peak(&pcm, 0, 0), 10_000, "foreign window: leak");
        assert_eq!(off_window_peak(&pcm, 2, 0), 10_000);
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------------
// Expected content from INDEPENDENT data (Task 052/054): the expectation is computed from what was recorded at the time of the command (session id, first
// accepted frame, number of frames), never from the report of the exporter under test. Numbers are ABSOLUTE and compared as such: a comparison modulo
// anything would accept material that is older by exactly the modulus.
// ---------------------------------------------------------------------------------------------------------------------------------------------------------

/// A contiguous range of absolute frame numbers `[first, first + count)` of one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpectedFrames {
    pub session: u8,
    pub first: u32,
    pub count: u32,
}

/// Position-wise comparison of a decoded sequence with an [`ExpectedFrames`] range. Every counter is a distinct failure class; `exact` means none of them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RangeCheck {
    pub expected: u32,
    pub decoded: usize,
    /// Positions that hold exactly the expected number of the expected session.
    pub in_place: usize,
    /// Pictures that could not be read (damaged, scaled, not a numbered picture, wrong CRC) - never counted as correct.
    pub unreadable: usize,
    /// Pictures of another session.
    pub foreign_session: usize,
    /// Pictures older than the range (e.g. material older by 65 536 pictures substituted for the right one).
    pub older: usize,
    /// Pictures newer than the range.
    pub newer: usize,
    /// Pictures inside the range but at a wrong position (a skipped, repeated or swapped picture).
    pub displaced: usize,
    /// Expected numbers that appear nowhere.
    pub missing: usize,
    /// Numbers that appear more than once.
    pub repeated: usize,
    pub exact: bool,
}

#[must_use]
pub fn check_range(frames: &[FrameRead], exp: ExpectedFrames) -> RangeCheck {
    let mut c = RangeCheck {
        expected: exp.count,
        decoded: frames.len(),
        ..RangeCheck::default()
    };
    let first = u64::from(exp.first);
    let end = first + u64::from(exp.count);
    let mut seen = vec![0u8; exp.count as usize];
    for (pos, f) in frames.iter().enumerate() {
        let (Some(i), Some(s)) = (f.index, f.session) else {
            c.unreadable += 1;
            continue;
        };
        if s != exp.session {
            c.foreign_session += 1;
            continue;
        }
        let i = u64::from(i);
        if i < first {
            c.older += 1;
        } else if i >= end {
            c.newer += 1;
        } else {
            let slot = (i - first) as usize;
            seen[slot] = seen[slot].saturating_add(1);
            if i - first == pos as u64 {
                c.in_place += 1;
            } else {
                c.displaced += 1;
            }
        }
    }
    c.missing = seen.iter().filter(|v| **v == 0).count();
    c.repeated = seen.iter().filter(|v| **v > 1).count();
    c.exact = c.decoded == exp.count as usize
        && c.in_place == exp.count as usize
        && c.unreadable == 0
        && c.foreign_session == 0;
    c
}

#[cfg(test)]
mod range_tests {
    use super::*;
    use crate::synth::{NUMBER_LIMIT, decode_frame_word, encode_frame_word, frame_check};

    fn seq(session: u8, first: u32, count: u32) -> Vec<FrameRead> {
        (first..first + count)
            .map(|n| FrameRead {
                index: Some(n),
                session: Some(session),
                marker: Some(0),
            })
            .collect()
    }
    fn exp(session: u8, first: u32, count: u32) -> ExpectedFrames {
        ExpectedFrames {
            session,
            first,
            count,
        }
    }

    /// Reproduction of the v1 defect (Task 054 pt 1): the old pattern wrote `n & 0xFFFF`, `check_sequence` expects `p + 1`, so the wrap shows as a false out-of-order picture, and
    /// a picture older by 65 536 is indistinguishable from the right one. 65 536 pictures at 60 FPS = 1092.267 s = 18 min 12.27 s.
    #[test]
    fn the_v1_numbering_wraps_at_65536_and_looks_like_a_reordering_while_v2_does_not() {
        let v1: Vec<FrameRead> = (65_534u32..65_540)
            .map(|n| FrameRead {
                index: Some(n & 0xFFFF),
                session: None,
                marker: Some(0),
            })
            .collect();
        let s = check_sequence(&v1);
        assert_eq!(
            (s.gaps, s.out_of_order),
            (0, 1),
            "v1 reports a false reordering at the wrap: {s:?}"
        );
        assert!((65_536.0_f64 / 60.0 - 1092.2667).abs() < 1e-3);
        assert_eq!(v1[2].index, Some(0), "number 65 536 reads as 0");
        let v2 = seq(3, 65_534, 6);
        assert_eq!(check_sequence(&v2).gaps, 0);
    }

    #[test]
    fn the_frame_word_round_trips_across_the_old_wrap_the_end_of_eight_hours_and_the_limit() {
        for n in (65_530u32..65_545)
            .chain(1_727_990..1_728_010)
            .chain((NUMBER_LIMIT as u32 - 5)..NUMBER_LIMIT as u32)
            .chain([0, 1, 131_071, 131_072, 131_073])
        {
            for s in [1u8, 7, 255] {
                assert_eq!(
                    decode_frame_word(encode_frame_word(n, s)),
                    Some((n, s)),
                    "n={n} s={s}"
                );
            }
        }
    }

    #[test]
    fn two_numbers_that_agree_modulo_65536_have_different_words() {
        for n in [0u32, 1, 65_534, 65_535, 1_000_000] {
            assert_ne!(
                encode_frame_word(n, 5),
                encode_frame_word(n + 65_536, 5),
                "n={n}"
            );
        }
    }

    #[test]
    fn every_single_bit_flip_of_the_word_is_rejected() {
        let w = encode_frame_word(1_234_567, 9);
        for bit in 0..40 {
            assert_eq!(
                decode_frame_word(w ^ (1u64 << bit)),
                None,
                "flipped bit {bit} was accepted"
            );
        }
        assert_eq!(frame_check(0, 0), 0);
    }

    #[test]
    fn a_clean_sequence_across_the_old_wrap_is_exact() {
        let c = check_range(&seq(3, 65_534, 5), exp(3, 65_534, 5));
        assert!(c.exact, "{c:?}");
    }

    #[test]
    fn a_missing_picture_is_found() {
        let mut f = seq(3, 65_534, 5);
        f.remove(2);
        let c = check_range(&f, exp(3, 65_534, 5));
        assert!(!c.exact && c.missing == 1 && c.decoded == 4, "{c:?}");
    }

    #[test]
    fn a_repeated_picture_and_a_swap_are_found() {
        let mut f = seq(3, 100, 5);
        f[3] = f[2];
        let c = check_range(&f, exp(3, 100, 5));
        assert!(!c.exact && c.repeated == 1 && c.missing == 1, "{c:?}");
        let mut f = seq(3, 100, 5);
        f.swap(1, 3);
        let c = check_range(&f, exp(3, 100, 5));
        assert!(!c.exact && c.displaced == 2 && c.missing == 0, "{c:?}");
    }

    #[test]
    fn material_older_by_exactly_65536_pictures_is_not_accepted() {
        // what a comparison modulo 65 536 (the v1 weakness) would have called correct
        let mut f = seq(3, 70_000, 5);
        f[2].index = Some(70_002 - 65_536);
        let c = check_range(&f, exp(3, 70_000, 5));
        assert!(!c.exact && c.older == 1 && c.missing == 1, "{c:?}");
    }

    #[test]
    fn a_picture_of_another_session_and_an_unreadable_picture_are_not_correct() {
        let mut f = seq(3, 10, 4);
        f[1].session = Some(4);
        f[2] = FrameRead {
            index: None,
            session: None,
            marker: None,
        };
        let c = check_range(&f, exp(3, 10, 4));
        assert!(
            !c.exact && c.foreign_session == 1 && c.unreadable == 1 && c.missing == 2,
            "{c:?}"
        );
    }

    #[test]
    fn a_shifted_range_with_a_consistent_report_is_still_wrong() {
        // the file and the report move together by 7 pictures: the expectation comes from the independent record
        let f = seq(3, 507, 20);
        let c = check_range(&f, exp(3, 500, 20));
        assert!(
            !c.exact && c.in_place == 0 && c.newer == 7 && c.missing == 7,
            "{c:?}"
        );
    }

    #[test]
    fn the_middle_of_a_clip_cut_out_is_found_as_a_count_and_position_error() {
        let mut f = seq(3, 0, 100);
        f.drain(40..60);
        let c = check_range(&f, exp(3, 0, 100));
        assert!(!c.exact && c.missing == 20 && c.displaced == 40, "{c:?}");
    }

    #[test]
    fn a_picture_count_that_is_too_long_is_not_exact() {
        let c = check_range(&seq(3, 0, 11), exp(3, 0, 10));
        assert!(!c.exact && c.newer == 1, "{c:?}");
    }
}
