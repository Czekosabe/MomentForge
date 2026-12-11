//! Captured audio tracks (Task 029, Phase 06-C): the seam between an audio source and the recorder, and the placement of captured packets on the
//! recording timeline.
//!
//! The recorder never knows where audio comes from: it asks an [`AudioFeed`] for the next [`AudioEvent`]. The real capture (WASAPI process loopback of ONE
//! verified process tree, `crates/audio-capture-win`, the only crate of the audio capture path with `unsafe`) implements the trait; this crate stays
//! `forbid(unsafe_code)`. One feed = one track; a feed never decides what to do about a lost source and never selects another one.
//!
//! **Working format (ADR 0061):** 48 kHz, 2 channels, signed 16-bit little-endian, interleaved - the format the capture asks the audio engine for
//! (`AUTOCONVERTPCM`), so no resampling or format conversion happens in this crate. The raw track files are muxed (AAC) exactly like the synthetic tracks.
//!
//! **Placement ([`Placer`]):** every packet carries the moment its first frame was recorded (`at`, from the QPC position of `GetBuffer`, converted to
//! [`Instant`] by the feed). Sample `s` of a track belongs to the moment `origin + s / RATE`; the expected start of a packet is therefore
//! `e = round((at - origin) * RATE)`. With `w` frames already placed:
//! * the first packet of a track is placed exactly at `e` (lead silence before it, or the part before the origin cut off as warm-up);
//! * `|e - w| <= tolerance` - the packet continues the track (timestamp jitter is absorbed, never accumulated: the next packet is judged again);
//! * `e > w + tolerance` - frames are MISSING (a gap of the source, a lost packet, a device clock slower than QPC): silence of `e - w` frames is inserted
//!   (counted: `gap_silence_frames`, `gap_events`);
//! * `e < w - tolerance` - the packet overlaps what was placed (a device clock faster than QPC): its first `w - e` frames are dropped (counted:
//!   `overlap_dropped_frames`, `overlap_events`).
//!
//! This keeps every track on the common timeline within the tolerance whatever the drift between the device clock and QPC; the insertions and drops ARE
//! the drift correction (no continuous resampling - Task 029 measures the drift first, see [`DriftFit`]). Frames recorded before the origin are warm-up
//! (counted), frames after the end of the video are counted (`after_end_frames`), and the end of the track is padded with silence to the exact length of
//! the video (`tail_pad_frames`) - a track is never silently shortened or stretched.
//!
//! **Accounting identity** (checked by [`TrackCounters::accounted`]):
//! `delivered_frames = placed_frames + warmup_frames + overlap_dropped_frames + after_end_frames` and
//! `file_frames = placed_frames + lead_silence_frames + gap_silence_frames + tail_pad_frames`.
//!
//! A packet flagged silent is placed as zeros; its data is never read (the capture does not copy it).
//!
//! **Drift correction (Task 030, [`Placer::with_drift_correction`]):** placement alone corrects a clock that runs at another rate by dropping or inserting
//! a block of more than [`DEFAULT_TOLERANCE_FRAMES`] frames whenever the error exceeds the tolerance - at 250 ppm a 2 ms jump of the waveform every
//! 8 s. With correction enabled, each track also tracks the rate of its source with an exponentially weighted fit of `time = a + b * source position`
//! (time constant [`CORRECTION_FIT_TAU`]; reset at a flagged discontinuity or when [`CORRECTION_OFF_LINE_RESET`] packets in a row lie off the fitted line -
//! an isolated outlier is left out of the fit and counted; a placement event resets only the filtered placement error) and, once that fit is reliable (span >= 5 s, standard error
//! <= 5 ppm) and shows |drift| >= [`CORRECTION_ENGAGE_PPM`], resamples the packets (cubic Hermite interpolation, streaming, about 2 frames of latency)
//! by `1 + (fit_ppm - Kp * placement_error)` - the feed-forward of the fit plus a bounded proportional term that pulls the measured placement error
//! back to zero. The correction is BOUNDED (|ppm| <= [`CORRECTION_MAX_PPM`]; a source outside the range is left to placement and counted); below
//! [`CORRECTION_RELEASE_PPM`] it disengages and packets pass bit-exact again. It corrects RATE only: a constant offset of the start is placed exactly by
//! the first packet (lead silence) and never resampled away. Every frame it adds or removes is counted, so the identity becomes
//! `delivered_frames + correction_added_frames - correction_removed_frames = placed_frames + warmup_frames + overlap_dropped_frames + after_end_frames`.
//!
//! **Placement smoothing (Task 031, L-240, [`Placer::with_smoothing`]):** a placement event cuts the waveform, and a cut is broadband (splatter into the
//! bands of other signals). With smoothing (default [`DEFAULT_SMOOTHING_FRAMES`] = 10 ms, raised-cosine ramps, at most [`MAX_SMOOTHING_FRAMES`]):
//! * gap: the placed frames before the inserted silence fade OUT and the first frames after it fade IN - the silence itself stays exact zeros;
//! * overlap: the last placed frames crossfade into the SAME stream `drop` frames later (the frames the overlap drops, then the packet's own), so the
//!   join is continuous; nothing but this track's own, already accepted frames is ever mixed;
//! * a lost or rejected source (`source_lost`): the frames already placed fade out; nothing pending after the loss is ever placed.
//!
//! It changes only frames that are still HELD (not yet written: the track worker holds [`HOLD`] of every track), so it adds no latency; a ramp
//! that would reach written frames is shortened and counted (`smoothing_short`). It never changes a count, a position or the length of a track (the
//! accounting identities are untouched), never amplifies (each gain <= 1, a crossfade's gains sum to 1) and leaves a track without events
//! bit-exact. Not smoothed: lead silence, packets the source flags as silent, the natural end of a source, the warm-up cut and the end of the video.
//! Every event is logged (bounded: [`MAX_PLACEMENT_EVENTS`], the rest counted in `placement_events_dropped`).

use crate::RecError;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Sample rate of every captured track.
pub const RATE: u32 = 48_000;
/// Channels of every captured track (interleaved).
pub const CHANNELS: u32 = 2;
/// Bytes of one frame (2 channels x 16 bits).
pub const BYTES_PER_FRAME: usize = 4;
/// Default placement tolerance: 2 ms. A packet that starts within 2 ms of where the track ends continues it (timestamp jitter); a larger difference is a
/// gap or an overlap and is corrected and counted.
pub const DEFAULT_TOLERANCE_FRAMES: u64 = 96;
/// How long a track waits before it writes placed audio (late packets of a slow source can still be placed, and a capture source hands a packet over only
/// after an identity check that started after it was read - up to about 100 ms plus the check): 500 ms.
pub const HOLD: Duration = Duration::from_millis(500);
/// Upper bound of the audio a track keeps in memory before it is written (placed but held, or received before the timeline exists): 3 s.
pub const MAX_HELD_FRAMES: u64 = 3 * RATE as u64;
/// Drift correction engages when the reliable fit shows at least this |drift| (ppm) ...
pub const CORRECTION_ENGAGE_PPM: f64 = 20.0;
/// ... and disengages below this one (hysteresis).
pub const CORRECTION_RELEASE_PPM: f64 = 10.0;
/// The largest rate correction (ppm): a source further off is left to placement (counted as out of range).
pub const CORRECTION_MAX_PPM: f64 = 1000.0;
/// Time constant of the rate fit of the correction.
pub const CORRECTION_FIT_TAU: Duration = Duration::from_secs(20);
/// The fit is reliable after this span of source time and below this standard error (ppm).
const CORRECTION_MIN_SPAN_S: f64 = 5.0;
const CORRECTION_MAX_SE_PPM: f64 = 5.0;
/// Proportional term: ppm per frame of (filtered) placement error, bounded, and the time constant of that filter.
const CORRECTION_KP_PPM_PER_FRAME: f64 = 4.0;
const CORRECTION_P_MAX_PPM: f64 = 200.0;
const CORRECTION_ERR_TAU_S: f64 = 1.0;
/// An engaged correction disengages only after its applied rate stayed below [`CORRECTION_RELEASE_PPM`] this long (a drift that only crosses zero
/// stays corrected).
const CORRECTION_RELEASE_AFTER_S: f64 = 10.0;

/// One packet of captured audio.
#[derive(Debug, Clone, Default)]
pub struct AudioPacket {
    /// Frames in the packet (one frame = one sample per channel).
    pub frames: u32,
    /// Interleaved s16 samples (`frames * CHANNELS` values). EMPTY for a silent packet: its data is never read.
    pub samples: Vec<i16>,
    /// The capture flagged the packet as silence (`AUDCLNT_BUFFERFLAGS_SILENT`).
    pub silent: bool,
    /// The moment the first frame of the packet was recorded (QPC position of the capture), `None` when the capture could not tell.
    pub at: Option<Instant>,
    /// Device position of the first frame (frames since the start of the stream); the drift estimate uses it.
    pub device_position: u64,
    /// `AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY`.
    pub discontinuity: bool,
    /// `AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR`: the time stamp is uncertain; the packet is placed right after the previous one.
    pub timestamp_error: bool,
}

/// One thing an audio source has to say.
#[derive(Debug)]
pub enum AudioEvent {
    Packet(AudioPacket),
    /// The source is gone (the process ended, its identity no longer matches, the capture failed): the track continues as counted silence and is
    /// never moved to another source.
    Lost(String),
    /// Nothing within the timeout.
    Idle,
    /// The feed has stopped and has nothing more.
    End,
}

/// What the source counts about its own stage.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioFeedStats {
    /// Packets and frames the capture returned.
    pub packets: u64,
    pub frames: u64,
    pub silent_packets: u64,
    /// Packets (and their frames) the feed's own bounded queue had to drop (oldest first) because the recorder did not take them in time.
    pub overflow_packets: u64,
    pub overflow_frames: u64,
    /// The most packets waiting in the feed's queue at one moment.
    pub max_queued: u64,
    /// Identity / process tree checks made while capturing.
    pub identity_checks: u64,
    /// Why the source was lost, if it was.
    pub lost_reason: Option<String>,
    /// Time from the activation request to a ready audio client.
    pub activation_ms: u64,
    /// The format the capture delivers, as text (for the report).
    pub format: String,
    /// Wake-ups of the capture thread and the longest time a packet waited between `GetBuffer` and its hand-over.
    pub wakeups: u64,
    pub max_handover_us: u64,
    /// Packets that were not flagged silent but came without data (placed as silence, counted; never read).
    pub null_data_packets: u64,
    /// Size of the capture buffer in frames, and the largest packet seen.
    pub buffer_frames: u64,
    pub max_packet_frames: u64,
    /// Packets whose capture position carried no usable time (QPC position 0).
    pub untimed_packets: u64,
    /// The smallest and largest time between the capture time stamp of a packet and the moment `GetBuffer` returned it (microseconds).
    pub lag_min_us: u64,
    pub lag_max_us: u64,
    /// Packets (and their frames) discarded at the end of the source because no identity check covered them (their origin was not proven).
    pub unverified_dropped_packets: u64,
    pub unverified_dropped_frames: u64,
    /// Failed identity checks (at most 1: the first failure ends the source for good, Task 030 L-238).
    pub identity_failures: u64,
    /// Level of the samples the source handed over (Task 030, L-232: the amplitude at the stage "received by the capture"): the largest |sample|, the
    /// sum of squares and the number of samples (both channels; silent packets excluded).
    pub sample_peak: u64,
    pub sample_sumsq: u128,
    pub sample_count: u64,
    /// What the source could observe of its clock (Task 030, L-230), as a JSON object; empty when not observed.
    pub clock: String,
}

/// An audio source of one track.
pub trait AudioFeed: Send {
    /// A short name for reports (never a private path).
    fn label(&self) -> String;
    /// Starts the capture. Called once, before the video encoder starts.
    fn begin(&mut self) -> Result<(), RecError>;
    /// The next event, waiting at most `timeout`.
    fn next(&mut self, timeout: Duration) -> AudioEvent;
    /// Stops the capture and releases its resources; idempotent. After it, `next` returns what was still queued and then `End`.
    fn stop(&mut self);
    fn stats(&self) -> AudioFeedStats;
}

/// Counters of one track (see the module documentation for the identity).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackCounters {
    pub delivered_packets: u64,
    pub delivered_frames: u64,
    /// Delivered frames flagged silent (written as zeros).
    pub silent_frames: u64,
    /// Delivered frames that are on the timeline (written).
    pub placed_frames: u64,
    pub warmup_frames: u64,
    pub overlap_dropped_frames: u64,
    pub overlap_events: u64,
    /// Silence before the first packet of the track (the source started after the origin).
    pub lead_silence_frames: u64,
    pub gap_silence_frames: u64,
    pub gap_events: u64,
    pub after_end_frames: u64,
    pub tail_pad_frames: u64,
    /// Frames already written to the track beyond the end of the video, cut off at the end (the video ended before real time did: its source was lost
    /// and the timeline was not filled; the audio had been written up to `HOLD` behind real time). The file is truncated to the video length.
    pub trimmed_frames: u64,
    pub untimed_packets: u64,
    pub discontinuities: u64,
    pub timestamp_errors: u64,
    /// The largest |expected start - track end| that was absorbed as jitter (frames).
    pub max_absorbed_error_frames: u64,
    /// Frames in the finished track.
    pub file_frames: u64,
    /// Drift correction (Task 030): frames the resampler added and removed, packets it resampled, how often it engaged, how often its fit was reset
    /// (a flagged discontinuity or several packets in a row off the fitted line), packets of a source outside its range, and the largest and the last applied correction (milli-ppm).
    pub correction_added_frames: u64,
    pub correction_removed_frames: u64,
    pub correction_packets: u64,
    pub correction_engagements: u64,
    pub correction_resets: u64,
    pub correction_out_of_range_packets: u64,
    pub correction_max_abs_mppm: u64,
    pub correction_last_mppm: i64,
    /// Samples the interpolation had to clip to the 16-bit range.
    pub correction_clipped_samples: u64,
    /// Packets whose time alone lay off the fitted line (left out of the fit; [`CORRECTION_OFF_LINE_RESET`] in a row reset it).
    pub correction_outliers: u64,
    /// Transitions back to pass-through: the first packet after a release is resampled once so the output lands exactly on the input grid (no skipped
    /// frame, no jump of phase); its frames are counted in `correction_added_frames` / `correction_removed_frames`.
    pub correction_release_packets: u64,
    /// Placement smoothing (Task 031, L-240; see [`Placer::with_smoothing`]): ramps that faded placed audio out before an inserted gap or a lost
    /// source, ramps that faded audio in after a gap, crossfades at a dropped overlap, frames whose samples a ramp changed, and ramps shorter than
    /// configured (not enough held or new audio). Smoothing never adds, drops or moves a frame: the identities above are unchanged.
    pub smoothing_fade_outs: u64,
    pub smoothing_fade_ins: u64,
    pub smoothing_crossfades: u64,
    pub smoothing_frames: u64,
    pub smoothing_short: u64,
    /// Placement events that did not fit into the bounded event log ([`MAX_PLACEMENT_EVENTS`]).
    pub placement_events_dropped: u64,
}

impl TrackCounters {
    /// Both identities of the module documentation hold.
    #[must_use]
    pub fn accounted(&self) -> bool {
        self.delivered_frames + self.correction_added_frames
            == self.correction_removed_frames
                + self.placed_frames
                + self.warmup_frames
                + self.overlap_dropped_frames
                + self.after_end_frames
            && self.file_frames + self.trimmed_frames
                == self.placed_frames
                    + self.lead_silence_frames
                    + self.gap_silence_frames
                    + self.tail_pad_frames
    }
}

/// Least-squares fit of `time = a + b * device_position` over the timed packets of a track: `1e9 / b` is the sample rate of the source measured with QPC,
/// so `(rate / RATE - 1) * 1e6` is the drift of the device clock against QPC in ppm. Constant memory (running sums around the first point).
#[derive(Debug, Clone, Copy, Default)]
pub struct DriftFit {
    n: u64,
    x0: u64,
    y0: i128,
    sx: f64,
    sy: f64,
    sxx: f64,
    sxy: f64,
    syy: f64,
}

impl DriftFit {
    pub fn add(&mut self, device_position: u64, at_ns: i128) {
        if self.n == 0 {
            self.x0 = device_position;
            self.y0 = at_ns;
        }
        let x = device_position as f64 - self.x0 as f64;
        let y = (at_ns - self.y0) as f64;
        self.n += 1;
        self.sx += x;
        self.sy += y;
        self.sxx += x * x;
        self.sxy += x * y;
        self.syy += y * y;
    }

    #[must_use]
    pub fn points(&self) -> u64 {
        self.n
    }

    /// Nanoseconds per frame, when at least two distinct positions were seen.
    #[must_use]
    pub fn ns_per_frame(&self) -> Option<f64> {
        let n = self.n as f64;
        let d = n * self.sxx - self.sx * self.sx;
        (self.n >= 2 && d > 0.0).then(|| (n * self.sxy - self.sx * self.sy) / d)
    }

    /// Drift of the source clock against QPC in parts per million (positive: the source delivers more frames per QPC second than nominal).
    #[must_use]
    pub fn ppm(&self, nominal_rate: u32) -> Option<f64> {
        self.ns_per_frame()
            .filter(|b| *b > 0.0)
            .map(|b| (1e9 / b / f64::from(nominal_rate) - 1.0) * 1e6)
    }

    /// Root-mean-square residual of the fit in microseconds (timestamp jitter around the straight line).
    #[must_use]
    pub fn residual_rms_us(&self) -> Option<f64> {
        let b = self.ns_per_frame()?;
        let n = self.n as f64;
        let a = (self.sy - b * self.sx) / n;
        // sum (y - a - b x)^2 expanded over the running sums
        let ss = self.syy - 2.0 * a * self.sy - 2.0 * b * self.sxy
            + n * a * a
            + 2.0 * a * b * self.sx
            + b * b * self.sxx;
        Some((ss.max(0.0) / n).sqrt() / 1000.0)
    }
}

/// Exponentially weighted least-squares fit of `time = a + b * position` (numerically stable running means; constant memory): the rate estimate of the
/// drift correction. `lambda` forgets older points.
#[derive(Debug, Clone, Copy, Default)]
pub struct EwFit {
    w: f64,
    mx: f64,
    my: f64,
    sxx: f64,
    sxy: f64,
    syy: f64,
    x0: u64,
    y0: i128,
    xmin: f64,
    xmax: f64,
    n: u64,
}

impl EwFit {
    pub fn add(&mut self, position: u64, at_ns: i128, lambda: f64) {
        if self.n == 0 {
            self.x0 = position;
            self.y0 = at_ns;
        }
        let x = position as f64 - self.x0 as f64;
        let y = (at_ns - self.y0) as f64;
        self.n += 1;
        self.w = self.w * lambda + 1.0;
        self.sxx *= lambda;
        self.sxy *= lambda;
        self.syy *= lambda;
        let dx = x - self.mx;
        let dy = y - self.my;
        self.mx += dx / self.w;
        self.my += dy / self.w;
        self.sxx += dx * (x - self.mx);
        self.sxy += dx * (y - self.my);
        self.syy += dy * (y - self.my);
        if self.n == 1 {
            self.xmin = x;
            self.xmax = x;
        }
        self.xmin = self.xmin.min(x);
        self.xmax = self.xmax.max(x);
    }

    /// The time (ns, on the scale of [`EwFit::add`]) the fit expects for `position`, when computable.
    #[must_use]
    pub fn predict_ns(&self, position: u64) -> Option<i128> {
        if self.n < 3 || self.sxx <= 0.0 {
            return None;
        }
        let b = self.sxy / self.sxx;
        let x = position as f64 - self.x0 as f64;
        Some(self.y0 + (self.my + b * (x - self.mx)).round() as i128)
    }

    /// (drift in ppm against the time base, its standard error in ppm, the span of positions seen in frames), when computable.
    #[must_use]
    pub fn estimate(&self, nominal_rate: u32) -> Option<(f64, f64, f64)> {
        if self.n < 3 || self.sxx <= 0.0 {
            return None;
        }
        let b = self.sxy / self.sxx;
        if b <= 0.0 {
            return None;
        }
        let var = ((self.syy - self.sxy * b) / self.w).max(0.0);
        let se_b = (var / self.sxx).sqrt();
        let ppm = (1e9 / b / f64::from(nominal_rate) - 1.0) * 1e6;
        Some((ppm, se_b / b * 1e6, self.xmax - self.xmin))
    }
}

/// Streaming cubic Hermite (Catmull-Rom) resampler of interleaved stereo s16. Keeps the last three input frames; `p` is the input position of the next
/// output frame in the coordinates `[history(3) | packet]`. While resampling it holds back one to two input frames (the interpolation needs the next
/// ones); when it stops ([`Resampler::pass`]) it emits them before the packet, so a release never skips audio. In pass-through the packet itself is
/// never copied or changed (bit-exact).
#[derive(Debug, Clone, Default)]
struct Resampler {
    hist: [[f32; 2]; 3],
    primed: bool,
    /// The last packet was resampled: the frames from `p` to the end of the history are still owed.
    active: bool,
    p: f64,
}

/// One frame of `input` (interleaved stereo), or silence for a packet without data.
fn frame_of(input: Option<&[i16]>, i: usize) -> [f32; 2] {
    input.map_or([0.0; 2], |s| [f32::from(s[2 * i]), f32::from(s[2 * i + 1])])
}

fn interpolate(
    x0: [f32; 2],
    x1: [f32; 2],
    x2: [f32; 2],
    x3: [f32; 2],
    f: f32,
    out: &mut Vec<i16>,
) -> u64 {
    let mut clipped = 0;
    for c in 0..2 {
        let y = x1[c]
            + 0.5
                * f
                * (x2[c] - x0[c]
                    + f * (2.0 * x0[c] - 5.0 * x1[c] + 4.0 * x2[c] - x3[c]
                        + f * (3.0 * (x1[c] - x2[c]) + x3[c] - x0[c])));
        let r = y.round();
        if !(-32768.0..=32767.0).contains(&r) {
            clipped += 1;
        }
        out.push(r.clamp(-32768.0, 32767.0) as i16);
    }
    clipped
}

impl Resampler {
    /// The last three input frames become the history.
    fn remember(&mut self, input: Option<&[i16]>, n: usize) {
        if !self.primed {
            self.hist = [frame_of(input, 0); 3];
            self.primed = true;
            self.p = 3.0;
        }
        for k in 0..3 {
            let back = 3 - k; // 3, 2, 1 frames from the end
            self.hist[k] = if n >= back {
                frame_of(input, n - back)
            } else {
                self.hist[k + n]
            };
        }
    }

    /// A packet of `n` frames (`None` = silence) that is NOT to be resampled. When the previous packet WAS resampled, the output stands between two
    /// input frames (`p`) and one to two input frames are still owed: this one packet is the TRANSITION - it is resampled once more with the step that
    /// lands exactly on the input grid at its last two frames (`s = (n + 1 - p) / m`, m = round(n + 1 - p): |s - 1| <= 0.5 / m, i.e. <= ~1000 ppm for
    /// a 10 ms packet - a continuous rate, no jump of phase and no skipped frame), and its last two frames are copied exactly. Returns the output of the
    /// transition (`Some`), or `None`: the packet passes untouched (bit-exact).
    fn pass(&mut self, input: Option<&[i16]>, n: usize) -> Option<(Vec<i16>, u64)> {
        let mut result = None;
        if self.active && self.primed && n >= 3 {
            let at = |i: usize| -> [f32; 2] {
                if i < 3 {
                    self.hist[i]
                } else {
                    frame_of(input, i - 3)
                }
            };
            let p0 = self.p.max(1.0);
            let target = (n + 1) as f64; // the index of frame n - 2 of the packet in [history(3) | packet]
            let m = (target - p0).round().max(1.0) as usize;
            let step = (target - p0) / m as f64;
            let mut out = Vec::with_capacity(2 * (m + 2));
            let mut clipped = 0;
            for j in 0..m {
                let p = p0 + j as f64 * step;
                let i = (p.floor() as usize).min(n);
                clipped += interpolate(
                    at(i - 1),
                    at(i),
                    at(i + 1),
                    at(i + 2),
                    (p - i as f64) as f32,
                    &mut out,
                );
            }
            for i in [n + 1, n + 2] {
                let f = at(i);
                out.extend([f[0] as i16, f[1] as i16]);
            }
            result = Some((out, clipped));
        }
        self.active = false;
        if n > 0 {
            self.remember(input, n);
        }
        self.p = 3.0;
        result
    }

    /// Resamples `n` frames (`input` interleaved, exactly `2 n` values; `None` = silence) with `step` input frames per output frame. Returns the output and
    /// the number of clipped samples.
    fn run(&mut self, input: Option<&[i16]>, n: usize, step: f64) -> (Vec<i16>, u64) {
        if n == 0 {
            return (Vec::new(), 0);
        }
        if !self.primed {
            self.remember(input, 0);
        }
        let mut clipped = 0u64;
        let len = 3 + n;
        let at = |i: usize| -> [f32; 2] {
            if i < 3 {
                self.hist[i]
            } else {
                frame_of(input, i - 3)
            }
        };
        let mut out = Vec::with_capacity(2 * (n + 2));
        let mut p = self.p.max(1.0);
        loop {
            let i = p.floor() as usize;
            if i + 2 >= len {
                break;
            }
            clipped += interpolate(
                at(i - 1),
                at(i),
                at(i + 1),
                at(i + 2),
                (p - i as f64) as f32,
                &mut out,
            );
            p += step;
        }
        self.p = p - n as f64;
        self.active = true;
        self.remember(input, n);
        (out, clipped)
    }
}

/// The state of the drift correction of one track.
#[derive(Debug, Clone, Default)]
struct Corrector {
    fit: EwFit,
    err_f: f64,
    engaged: bool,
    ff_ppm: f64,
    /// Seconds the applied correction has stayed below the release level (it disengages after `CORRECTION_RELEASE_AFTER_S`).
    quiet_s: f64,
    /// Consecutive packets whose time did not lie on the fitted line (an isolated one is ignored; [`CORRECTION_OFF_LINE_RESET`] in a row reset the fit).
    off_line: u32,
    rs: Resampler,
}

/// Consecutive packets off the fitted line (by more than the tolerance) after which the time line of the source is taken to have jumped and the fit starts
/// over; a single outlier (a late scheduling of the capture) is left out of the fit and counted (`correction_outliers`).
pub const CORRECTION_OFF_LINE_RESET: u32 = 3;

/// Default length of the placement smoothing ramps (Task 031, L-240): 10 ms. Chosen from the measured splatter (`tests/placement_spectrum.rs` of
/// `audio-capture-win`, worst case over gaps and overlaps of 97..2400 frames, roles A and B, 8 phases): 5 ms left -60.8 dB in the nearest foreign
/// band (no margin to the 60 dB crosstalk threshold), 8 ms -69.8 dB, 10 ms -71.5 dB; see docs/phases/AUDIO_QUALITY_SOURCE_TRUST.md.
pub const DEFAULT_SMOOTHING_FRAMES: u64 = 480;
/// The longest ramp a caller may configure (20 ms): smoothing works on what the track holds anyway ([`HOLD`]), it never holds more.
pub const MAX_SMOOTHING_FRAMES: u64 = 960;
/// Bound of the placement event log of one track (the counters keep counting beyond it).
pub const MAX_PLACEMENT_EVENTS: usize = 256;

/// What happened at a placement event of a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementEventKind {
    /// Silence was inserted (frames missing).
    Gap,
    /// Frames of a packet that overlapped the placed audio were dropped.
    Overlap,
    /// The source was lost (identity, capture failure, refused packet): nothing more of it is placed.
    Loss,
}

/// One placement event of a track (bounded log, [`MAX_PLACEMENT_EVENTS`]): where on the timeline it happened (frames from the origin), how many frames
/// it inserted or dropped (0 for a loss) and how many placed frames its smoothing changed (0 without smoothing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacementEvent {
    pub kind: PlacementEventKind,
    pub at_frame: u64,
    pub frames: u64,
    pub smoothed_frames: u64,
}

/// Gain of frame `i` of a rising raised-cosine ramp of `c` frames: strictly between 0 and 1, symmetric, so a fade-out (the same ramp read backwards)
/// followed by a fade-in sums to a smooth notch and a crossfade `a * (1 - g) + b * g` never leaves the range of its two inputs.
fn ramp_gain(i: u64, c: u64) -> f64 {
    0.5 * (1.0 - (std::f64::consts::PI * (i + 1) as f64 / (c + 1) as f64).cos())
}

fn scaled(v: i16, g: f64) -> i16 {
    // |v * g| <= |v| for 0 <= g <= 1: no clipping is possible
    (f64::from(v) * g).round() as i16
}

/// A piece of a track that is ready to be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    /// Interleaved samples.
    Data(Vec<i16>),
    /// That many frames of silence.
    Silence(u64),
}

impl Segment {
    #[must_use]
    pub fn frames(&self) -> u64 {
        match self {
            Segment::Data(v) => (v.len() / CHANNELS as usize) as u64,
            Segment::Silence(n) => *n,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SegKind {
    Data,
    Lead,
    Gap,
}

/// Places packets of one track on the timeline (pure: no clock, no I/O; the caller passes the time of each packet relative to the origin).
#[derive(Debug)]
pub struct Placer {
    rate: u32,
    tolerance: u64,
    /// Frames placed so far (the end of the track's timeline).
    end: u64,
    /// Frames already handed out for writing.
    written: u64,
    held: VecDeque<(SegKind, Segment)>,
    pub counters: TrackCounters,
    pub drift: DriftFit,
    finished: bool,
    correction: Option<Corrector>,
    /// Length of the smoothing ramps in frames (0 = off: placement exactly as in Task 029/030).
    smoothing: u64,
    events: Vec<PlacementEvent>,
    lost: bool,
}

impl Placer {
    #[must_use]
    pub fn new(rate: u32, tolerance_frames: u64) -> Placer {
        Placer {
            rate,
            tolerance: tolerance_frames,
            end: 0,
            written: 0,
            held: VecDeque::new(),
            counters: TrackCounters::default(),
            drift: DriftFit::default(),
            finished: false,
            correction: None,
            smoothing: 0,
            events: Vec::new(),
            lost: false,
        }
    }

    /// Smooths the edges of placement events (Task 031, L-240) with raised-cosine ramps of `frames` frames (at most [`MAX_SMOOTHING_FRAMES`]; 0 = off):
    /// * inserted gap: the placed audio before it fades out, the audio after it fades in (the gap itself stays silence of the same length);
    /// * dropped overlap: the last placed frames are crossfaded with the time-aligned frames of the SAME packet that the overlap drops (both are frames
    ///   of this track's own source that reached the placer; nothing of another track is ever used), then the packet continues as before;
    /// * lost source ([`Placer::source_lost`]): the placed audio fades out; nothing is placed after the loss (no pending, unconfirmed frame is used).
    ///
    /// Only frames the track still holds (not yet written) are changed, so a ramp may be shorter than configured (counted). Frame counts, positions
    /// and the accounting identities are unchanged; a track without placement events is written bit-exact. Lead silence (a source that starts after
    /// the origin), silence flagged by the source itself, the natural end of a source and the end of the video are not smoothed.
    #[must_use]
    pub fn with_smoothing(mut self, frames: u64) -> Placer {
        self.smoothing = frames.min(MAX_SMOOTHING_FRAMES);
        self
    }

    /// The placement events of the track so far (bounded; `counters.placement_events_dropped` counts the rest).
    #[must_use]
    pub fn events(&self) -> &[PlacementEvent] {
        &self.events
    }

    fn log_event(&mut self, kind: PlacementEventKind, at_frame: u64, frames: u64, smoothed: u64) {
        if self.events.len() < MAX_PLACEMENT_EVENTS {
            self.events.push(PlacementEvent {
                kind,
                at_frame,
                frames,
                smoothed_frames: smoothed,
            });
        } else {
            self.counters.placement_events_dropped += 1;
        }
    }

    /// Frames of placed audio data at the end of the held (unwritten) part of the track, up to `max` (stops at any silence).
    fn held_tail_data(&self, max: u64) -> u64 {
        let mut n = 0;
        for (kind, seg) in self.held.iter().rev() {
            match (kind, seg) {
                (SegKind::Data, Segment::Data(v)) => {
                    n += (v.len() / CHANNELS as usize) as u64;
                    if n >= max {
                        return max;
                    }
                }
                _ => break,
            }
        }
        n.min(max)
    }

    /// Applies `f(index in the window, frame)` to the last `c` held data frames (index 0 = the first of them); `c <= held_tail_data(c)`.
    fn map_tail(&mut self, c: u64, mut f: impl FnMut(u64, &mut [i16])) {
        let ch = CHANNELS as usize;
        let mut left = c;
        for (kind, seg) in self.held.iter_mut().rev() {
            if left == 0 {
                break;
            }
            let (SegKind::Data, Segment::Data(v)) = (*kind, seg) else {
                break;
            };
            let frames = (v.len() / ch) as u64;
            let take = left.min(frames);
            for j in 0..take {
                let fi = usize::try_from(frames - 1 - j).unwrap_or(0);
                f(left - 1 - j, &mut v[fi * ch..fi * ch + ch]);
            }
            left -= take;
        }
    }

    /// Fades the end of the placed audio out (before a gap or at a loss); returns the frames changed.
    fn fade_out_tail(&mut self) -> u64 {
        let c = self.held_tail_data(self.smoothing);
        if c == 0 {
            return 0;
        }
        self.map_tail(c, |i, fr| {
            let g = ramp_gain(c - 1 - i, c);
            for s in fr {
                *s = scaled(*s, g);
            }
        });
        self.counters.smoothing_fade_outs += 1;
        self.counters.smoothing_frames += c;
        if c < self.smoothing {
            self.counters.smoothing_short += 1;
        }
        c
    }

    /// Fades the first frames of `v` (interleaved, about to be placed after a gap or after placed silence) in; returns the frames changed.
    fn fade_in_head(&mut self, v: &mut [i16]) -> u64 {
        let ch = CHANNELS as usize;
        let c = ((v.len() / ch) as u64).min(self.smoothing);
        if c == 0 {
            return 0;
        }
        for (i, fr) in v
            .chunks_exact_mut(ch)
            .take(usize::try_from(c).unwrap_or(0))
            .enumerate()
        {
            let g = ramp_gain(i as u64, c);
            for s in fr {
                *s = scaled(*s, g);
            }
        }
        self.counters.smoothing_fade_ins += 1;
        self.counters.smoothing_frames += c;
        if c < self.smoothing {
            self.counters.smoothing_short += 1;
        }
        c
    }

    /// The source of the track is lost (Task 031, L-240): with smoothing, the placed audio fades out (only frames that were already placed - never a
    /// pending frame of the source); the loss is logged. The caller places nothing of the source afterwards.
    pub fn source_lost(&mut self) {
        if self.finished || self.lost {
            return;
        }
        self.lost = true;
        let smoothed = if self.smoothing > 0 {
            self.fade_out_tail()
        } else {
            0
        };
        self.log_event(PlacementEventKind::Loss, self.end, 0, smoothed);
    }

    /// A placer that also corrects the drift of its source's clock (see the module documentation).
    #[must_use]
    pub fn with_drift_correction(rate: u32, tolerance_frames: u64) -> Placer {
        Placer {
            correction: Some(Corrector::default()),
            ..Placer::new(rate, tolerance_frames)
        }
    }

    /// The correction applied now, in ppm (0 when not engaged).
    #[must_use]
    pub fn correction_ppm(&self) -> f64 {
        self.counters.correction_last_mppm as f64 / 1000.0
    }

    /// Updates the rate estimate with one packet and resamples it when the correction is engaged.
    fn correct(&mut self, p: AudioPacket, at_ns: Option<i128>, e: Option<i128>) -> AudioPacket {
        let rate = f64::from(self.rate);
        let first = self.end == 0 && self.counters.placed_frames == 0;
        let (end, tolerance) = (self.end, self.tolerance);
        let Some(c) = self.correction.as_mut() else {
            return p;
        };
        let n = p.frames as usize;
        let secs = n as f64 / rate;
        let mut reset = p.discontinuity;
        if let (Some(t), Some(e)) = (at_ns, e) {
            if !first {
                let err = (e - i128::from(end)) as f64;
                if err.abs() > tolerance as f64 {
                    // placement inserts or drops a block now: the error starts over (the rate of the source is unchanged, so the fit is kept)
                    c.err_f = 0.0;
                } else {
                    c.err_f += (err - c.err_f) * (secs / CORRECTION_ERR_TAU_S).min(1.0);
                }
            }
            // a packet off the fitted line: one alone is an outlier of the time stamp (left out of the fit, counted); several in a row mean the time
            // line of the source itself jumped (its position and its time no longer lie on the line): the fit starts over
            let tolerance_ns = i128::from(tolerance) * 1_000_000_000 / i128::from(self.rate);
            let off = c
                .fit
                .predict_ns(p.device_position)
                .is_some_and(|y| (y - t).abs() > tolerance_ns);
            c.off_line = if off { c.off_line + 1 } else { 0 };
            if c.off_line >= CORRECTION_OFF_LINE_RESET {
                reset = true;
            }
            if reset {
                c.fit = EwFit::default();
                c.err_f = 0.0;
                c.off_line = 0;
                c.engaged = false;
                self.counters.correction_resets += 1;
            }
            if off && !reset {
                self.counters.correction_outliers += 1;
            } else {
                c.fit.add(
                    p.device_position,
                    t,
                    (-secs / CORRECTION_FIT_TAU.as_secs_f64()).exp(),
                );
            }
        } else if reset {
            c.fit = EwFit::default();
            c.err_f = 0.0;
            c.off_line = 0;
            c.engaged = false;
            self.counters.correction_resets += 1;
        }
        // not (yet) reliable: an engaged correction keeps its last rate until the fit is reliable again or reset
        if let Some((ppm, se, span)) = c.fit.estimate(self.rate)
            && span >= CORRECTION_MIN_SPAN_S * rate
            && se <= CORRECTION_MAX_SE_PPM
        {
            if ppm.abs() > CORRECTION_MAX_PPM {
                c.engaged = false;
                self.counters.correction_out_of_range_packets += 1;
            } else if !c.engaged && ppm.abs() >= CORRECTION_ENGAGE_PPM {
                c.engaged = true;
                c.quiet_s = 0.0;
                self.counters.correction_engagements += 1;
            }
            c.ff_ppm = ppm;
        }
        let mut applied = if c.engaged {
            let pterm = (CORRECTION_KP_PPM_PER_FRAME * c.err_f)
                .clamp(-CORRECTION_P_MAX_PPM, CORRECTION_P_MAX_PPM);
            (c.ff_ppm - pterm).clamp(-CORRECTION_MAX_PPM, CORRECTION_MAX_PPM)
        } else {
            0.0
        };
        if c.engaged {
            c.quiet_s = if applied.abs() < CORRECTION_RELEASE_PPM {
                c.quiet_s + secs
            } else {
                0.0
            };
            if c.quiet_s >= CORRECTION_RELEASE_AFTER_S {
                c.engaged = false;
                applied = 0.0;
            }
        }
        let has_data = !p.silent && p.samples.len() >= n * CHANNELS as usize;
        let input = if has_data { Some(&p.samples[..]) } else { None };
        if !c.engaged {
            // pass-through: the packet is untouched (the resampler remembers its end for a seamless start) - except the first packet after a
            // release, which is the transition back onto the input grid (Resampler::pass; its frames are counted like any resampled packet)
            self.counters.correction_last_mppm = 0;
            let Some((out, clipped)) = c.rs.pass(input, n) else {
                return p;
            };
            let m = out.len() / CHANNELS as usize;
            self.counters.correction_release_packets += 1;
            self.counters.correction_clipped_samples += clipped;
            if m > n {
                self.counters.correction_added_frames += (m - n) as u64;
            } else {
                self.counters.correction_removed_frames += (n - m) as u64;
            }
            return AudioPacket {
                frames: u32::try_from(m).unwrap_or(u32::MAX),
                samples: out,
                silent: false,
                ..p
            };
        }
        let (out, clipped) = c.rs.run(input, n, 1.0 + applied * 1e-6);
        let m = out.len() / CHANNELS as usize;
        self.counters.correction_packets += 1;
        self.counters.correction_clipped_samples += clipped;
        if m > n {
            self.counters.correction_added_frames += (m - n) as u64;
        } else {
            self.counters.correction_removed_frames += (n - m) as u64;
        }
        let mppm = (applied * 1000.0).round() as i64;
        self.counters.correction_last_mppm = mppm;
        self.counters.correction_max_abs_mppm = self
            .counters
            .correction_max_abs_mppm
            .max(mppm.unsigned_abs());
        AudioPacket {
            frames: u32::try_from(m).unwrap_or(u32::MAX),
            samples: if has_data { out } else { Vec::new() },
            ..p
        }
    }

    /// Frames placed so far (the length of the track up to now).
    #[must_use]
    pub fn end(&self) -> u64 {
        self.end
    }

    /// Frames placed but not yet handed out.
    #[must_use]
    pub fn held_frames(&self) -> u64 {
        self.end - self.written
    }

    /// Counts a packet that never reaches the timeline because it arrived before the timeline existed and the bounded pre-roll dropped it.
    pub fn count_warmup(&mut self, p: &AudioPacket) {
        self.count_delivery(p);
        self.counters.warmup_frames += u64::from(p.frames);
    }

    fn count_delivery(&mut self, p: &AudioPacket) {
        self.counters.delivered_packets += 1;
        self.counters.delivered_frames += u64::from(p.frames);
        if p.silent {
            self.counters.silent_frames += u64::from(p.frames);
        }
        if p.discontinuity {
            self.counters.discontinuities += 1;
        }
        if p.timestamp_error {
            self.counters.timestamp_errors += 1;
        }
    }

    fn push(&mut self, kind: SegKind, seg: Segment) {
        let n = seg.frames();
        if n == 0 {
            return;
        }
        self.end += n;
        match kind {
            SegKind::Data => self.counters.placed_frames += n,
            SegKind::Lead => self.counters.lead_silence_frames += n,
            SegKind::Gap => self.counters.gap_silence_frames += n,
        }
        // neighbouring silences are merged (bounded number of segments for a silent source)
        if let (SegKind::Data, Segment::Data(_)) = (kind, &seg) {
        } else if let Some((k, Segment::Silence(m))) = self.held.back_mut()
            && *k == kind
            && let Segment::Silence(add) = seg
        {
            *m += add;
            return;
        }
        self.held.push_back((kind, seg));
    }

    /// Places one packet. `at_ns`: the moment of its first frame relative to the origin of the timeline, in nanoseconds (negative: before the origin);
    /// `None` when the packet has no usable time stamp (it then continues the track).
    pub fn place(&mut self, p: AudioPacket, at_ns: Option<i128>) {
        if self.finished {
            self.count_delivery(&p);
            self.counters.after_end_frames += u64::from(p.frames);
            return;
        }
        self.count_delivery(&p);
        if p.frames == 0 {
            return;
        }
        let at_ns = if p.timestamp_error { None } else { at_ns };
        // round(t * rate / 1e9), exact in integers
        let expected = at_ns.map(|t| {
            let num = t * i128::from(self.rate);
            if num >= 0 {
                (num + 500_000_000) / 1_000_000_000
            } else {
                (num - 500_000_000) / 1_000_000_000
            }
        });
        if let Some(t) = at_ns {
            self.drift.add(p.device_position, t);
        }
        let mut p = p;
        if self.correction.is_some() {
            p = self.correct(p, at_ns, expected);
        }
        let n = u64::from(p.frames);
        if n == 0 {
            return;
        }
        let mut skip = 0u64;
        // placement event of this packet (Task 031: logged, and smoothed when smoothing is on): (kind, at, frames inserted/dropped, frames smoothed)
        let mut event: Option<(PlacementEventKind, u64, u64, u64)> = None;
        let mut fade_in = false;
        let has_data = !p.silent && p.samples.len() >= (n * u64::from(CHANNELS)) as usize;
        match expected {
            None => self.counters.untimed_packets += 1,
            Some(e) => {
                if e + i128::from(n) <= 0 {
                    self.counters.warmup_frames += n;
                    return;
                }
                let e = if e < 0 {
                    skip = u64::try_from(-e).unwrap_or(0);
                    self.counters.warmup_frames += skip;
                    0u64
                } else {
                    u64::try_from(e).unwrap_or(u64::MAX)
                };
                let end = self.end;
                // the FIRST packet of a track is placed exactly (a source that starts after the origin gets exact lead silence): absorbing its offset
                // into the tolerance would shift the whole track by up to the tolerance (found by the inter-track check of Task 029: -4.5 ms)
                let first = end == 0 && self.counters.placed_frames == 0;
                if e > end + self.tolerance || (first && e > end) {
                    let kind = if self.counters.placed_frames == 0 {
                        SegKind::Lead
                    } else {
                        SegKind::Gap
                    };
                    let mut smoothed = 0;
                    if kind == SegKind::Gap {
                        self.counters.gap_events += 1;
                        if self.smoothing > 0 {
                            smoothed = self.fade_out_tail();
                            fade_in = true;
                        }
                    }
                    self.push(kind, Segment::Silence(e - end));
                    if kind == SegKind::Gap {
                        event = Some((PlacementEventKind::Gap, end, e - end, smoothed));
                    }
                } else if e + self.tolerance < end {
                    let drop = (end - e).min(n - skip);
                    let mut smoothed = 0;
                    if self.smoothing > 0 {
                        let (s, fi) = self.smooth_overlap(&p, has_data, skip, drop);
                        smoothed = s;
                        fade_in = fi;
                    }
                    skip += drop;
                    self.counters.overlap_dropped_frames += drop;
                    self.counters.overlap_events += 1;
                    event = Some((PlacementEventKind::Overlap, end, drop, smoothed));
                } else {
                    self.counters.max_absorbed_error_frames =
                        self.counters.max_absorbed_error_frames.max(e.abs_diff(end));
                }
            }
        }
        let rest = n - skip;
        if rest > 0 {
            if !has_data {
                // a silent packet's data is never read; a packet without enough samples (never produced by the capture) is placed as silence too
                self.push(SegKind::Data, Segment::Silence(rest));
            } else {
                let from = (skip * u64::from(CHANNELS)) as usize;
                let to = (n * u64::from(CHANNELS)) as usize;
                let mut v = p.samples;
                v.truncate(to);
                v.drain(..from);
                if fade_in {
                    let c = self.fade_in_head(&mut v);
                    if let Some(ev) = event.as_mut() {
                        ev.3 += c;
                    }
                }
                self.push(SegKind::Data, Segment::Data(v));
            }
        }
        if let Some((kind, at, frames, smoothed)) = event {
            self.log_event(kind, at, frames, smoothed);
        }
    }

    /// Smoothing of a dropped overlap of `drop` frames (packet frames `skip..skip + drop` lie on already placed audio). The source stream is
    /// continuous - the packet follows the placed audio - so dropping makes the waveform jump `drop` frames ahead. The last `c` placed frames are
    /// crossfaded with the SAME stream `skip + drop` frames later: for the window frame `i` that is placed frame `i + skip + drop` of the window while it
    /// exists, else packet frame `i + skip + drop - c` (a warm-up or dropped frame); the frame placed next (`skip + drop`) continues it seamlessly. All frames
    /// come from this track's own source. Without placed audio before it the packet fades in; a silent packet after placed audio fades it out.
    /// Returns (frames changed, whether the packet must fade in).
    fn smooth_overlap(
        &mut self,
        p: &AudioPacket,
        has_data: bool,
        skip: u64,
        drop: u64,
    ) -> (u64, bool) {
        let c = self.held_tail_data(self.smoothing);
        if c == 0 {
            return (0, has_data);
        }
        if !has_data {
            return (self.fade_out_tail(), false);
        }
        let ch = CHANNELS as usize;
        // the original window (bounded: c <= MAX_SMOOTHING_FRAMES)
        let mut orig: Vec<i16> = vec![0; usize::try_from(c).unwrap_or(0) * ch];
        self.map_tail(c, |i, fr| {
            let at = usize::try_from(i).unwrap_or(0) * ch;
            orig[at..at + ch].copy_from_slice(fr);
        });
        // the stream jumps from the last placed frame to packet frame `skip + drop` (the frames before `skip` are warm-up, the next `drop` are dropped)
        let jump = skip + drop;
        let later = |i: u64| -> &[i16] {
            if i + jump < c {
                let at = usize::try_from(i + jump).unwrap_or(0) * ch;
                &orig[at..at + ch]
            } else {
                let at = usize::try_from(i + jump - c).unwrap_or(0) * ch;
                &p.samples[at..at + ch]
            }
        };
        let mixed: Vec<i16> = (0..c)
            .flat_map(|i| {
                let g = ramp_gain(i, c);
                let (a, b) = (&orig[usize::try_from(i).unwrap_or(0) * ch..], later(i));
                (0..ch).map(move |k| {
                    (f64::from(a[k]) * (1.0 - g) + f64::from(b[k]) * g).round() as i16
                })
            })
            .collect();
        self.map_tail(c, |i, fr| {
            let at = usize::try_from(i).unwrap_or(0) * ch;
            fr.copy_from_slice(&mixed[at..at + ch]);
        });
        self.counters.smoothing_crossfades += 1;
        self.counters.smoothing_frames += c;
        if c < self.smoothing {
            self.counters.smoothing_short += 1;
        }
        (c, false)
    }

    /// Hands out every placed frame before `limit` (frames from the origin), splitting a segment at the limit.
    pub fn take_ready(&mut self, limit: u64) -> Vec<Segment> {
        let mut out = Vec::new();
        while self.written < limit {
            let Some((kind, seg)) = self.held.pop_front() else {
                break;
            };
            let n = seg.frames();
            if self.written + n <= limit {
                self.written += n;
                out.push(seg);
            } else {
                let first = limit - self.written;
                let (a, b) = split(seg, first);
                self.written += first;
                out.push(a);
                self.held.push_front((kind, b));
            }
        }
        out
    }

    /// Ends the track at exactly `target` frames: hands out what is placed up to the target, counts what lies beyond it (delivered frames as
    /// `after_end_frames`, inserted silence is simply not written) and pads with silence up to the target. Later packets count as after the end.
    pub fn finish(&mut self, target: u64) -> Vec<Segment> {
        if self.written > target {
            // already written beyond the end of the video: cut back (the caller truncates the file to `file_frames`)
            self.counters.trimmed_frames = self.written - target;
            self.written = target;
        }
        let mut out = self.take_ready(target);
        // whatever is still held lies beyond the target
        while let Some((kind, seg)) = self.held.pop_front() {
            let n = seg.frames();
            self.end -= n;
            match kind {
                SegKind::Data => {
                    self.counters.placed_frames -= n;
                    self.counters.after_end_frames += n;
                }
                SegKind::Lead => self.counters.lead_silence_frames -= n,
                SegKind::Gap => self.counters.gap_silence_frames -= n,
            }
        }
        if self.written < target {
            let pad = target - self.written;
            self.counters.tail_pad_frames += pad;
            self.written = target;
            self.end = target;
            out.push(Segment::Silence(pad));
        }
        self.finished = true;
        self.counters.file_frames = self.written;
        out
    }
}

fn split(seg: Segment, first: u64) -> (Segment, Segment) {
    match seg {
        Segment::Silence(n) => (Segment::Silence(first), Segment::Silence(n - first)),
        Segment::Data(mut v) => {
            let b = v.split_off((first * u64::from(CHANNELS)) as usize);
            (Segment::Data(v), Segment::Data(b))
        }
    }
}

/// Signed nanoseconds from `origin` to `at`.
#[must_use]
pub fn ns_since(origin: Instant, at: Instant) -> i128 {
    if at >= origin {
        i128::try_from(at.duration_since(origin).as_nanos()).unwrap_or(i128::MAX)
    } else {
        -i128::try_from(origin.duration_since(at).as_nanos()).unwrap_or(i128::MAX)
    }
}

/// Frames of `d` at the track rate (rounded down).
#[must_use]
pub fn frames_of(d: Duration) -> u64 {
    u64::try_from(d.as_nanos() * u128::from(RATE) / 1_000_000_000).unwrap_or(u64::MAX)
}

/// The report of one captured track.
#[derive(Debug, Clone, Default)]
pub struct AudioTrackReport {
    pub label: String,
    pub counters: TrackCounters,
    pub feed: AudioFeedStats,
    /// Drift of the source clock against QPC (ppm) and the timestamp jitter around the fit, when measurable.
    pub drift_ppm: Option<f64>,
    pub drift_points: u64,
    pub timestamp_rms_us: Option<f64>,
    /// When the source was lost (milliseconds after the origin of the timeline), and why.
    pub lost_at_ms: Option<u64>,
    pub lost_reason: Option<String>,
    /// The first packet placed (milliseconds after the origin), if any.
    pub first_at_ms: Option<i64>,
    /// The most frames the track held in memory at one moment.
    pub max_held_frames: u64,
    /// An I/O or capture error that ended the track early (the rest is silence).
    pub fault: Option<String>,
    /// Packets refused because they disagreed with themselves (the source was not trusted afterwards; never placed).
    pub rejected_packets: u64,
    /// Placement events of the track (Task 031; bounded, [`MAX_PLACEMENT_EVENTS`]): where gaps were inserted, overlaps dropped and the source lost.
    pub placement_events: Vec<PlacementEvent>,
}

/// Interleaved s16 samples as little-endian bytes.
pub fn samples_le(v: &[i16], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(v.len() * 2);
    for s in v {
        out.extend_from_slice(&s.to_le_bytes());
    }
}

/// Checks a feed's packet for internal consistency (the capture must never hand over a packet that disagrees with itself).
pub fn check_packet(p: &AudioPacket) -> Result<(), RecError> {
    if !p.silent && p.samples.len() != p.frames as usize * CHANNELS as usize {
        return Err(RecError(format!(
            "an audio packet of {} frames carries {} samples",
            p.frames,
            p.samples.len()
        )));
    }
    if p.silent && !p.samples.is_empty() {
        return Err(RecError("a silent audio packet carries data".into()));
    }
    Ok(())
}

/// What the recorder tells the track worker, and what the worker reports back while it runs.
#[derive(Debug, Default)]
pub struct TrackControl {
    /// The exact length of the tracks in frames, set once the video has ended: the worker then drains its sources and ends every track at it.
    pub target: std::sync::Mutex<Option<u64>>,
    /// Abandon the tracks without finishing them (a simulated crash: the files stay as they are).
    pub abort: std::sync::atomic::AtomicBool,
    /// A write error that ends the recording (the first one).
    pub fault: std::sync::Mutex<Option<String>>,
    /// The write error was a full volume.
    pub disk_full: std::sync::atomic::AtomicBool,
}

/// Longest the worker keeps capturing after the target was set, waiting for the audio of the last moments of the video to arrive.
pub const FINISH_WAIT: Duration = Duration::from_millis(400);

fn write_segments<W: std::io::Write>(
    f: &mut W,
    segs: &[Segment],
    buf: &mut Vec<u8>,
) -> std::io::Result<()> {
    const ZEROS: [u8; 4096] = [0u8; 4096];
    for s in segs {
        match s {
            Segment::Data(v) => {
                samples_le(v, buf);
                f.write_all(buf)?;
            }
            Segment::Silence(n) => {
                let mut left = usize::try_from(*n)
                    .unwrap_or(usize::MAX)
                    .saturating_mul(BYTES_PER_FRAME);
                while left > 0 {
                    let k = left.min(ZEROS.len());
                    f.write_all(&ZEROS[..k])?;
                    left -= k;
                }
            }
        }
    }
    Ok(())
}

fn is_full(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::StorageFull || matches!(e.raw_os_error(), Some(112 | 39))
}

/// Runs the captured tracks of one recording (one thread): takes packets from every feed, places them on the timeline that starts at `origin` (set by the
/// video stage when its clock starts), writes what is older than [`HOLD`] and, once `ctl.target` is set, ends every track at exactly that many frames.
/// Memory is bounded: at most [`MAX_HELD_FRAMES`] per track are held (before the origin exists, older packets are counted as warm-up and dropped).
pub fn run_tracks<W: std::io::Write>(
    mut feeds: Vec<Box<dyn AudioFeed>>,
    mut files: Vec<W>,
    origin: &std::sync::OnceLock<Instant>,
    ctl: &TrackControl,
    tolerance_frames: u64,
    drift_correction: bool,
    smoothing_frames: u64,
) -> Vec<AudioTrackReport> {
    use std::sync::atomic::Ordering;
    let n = feeds.len();
    let mut placers: Vec<Placer> = (0..n)
        .map(|_| {
            if drift_correction {
                Placer::with_drift_correction(RATE, tolerance_frames)
            } else {
                Placer::new(RATE, tolerance_frames)
            }
            .with_smoothing(smoothing_frames)
        })
        .collect();
    let mut pre: Vec<VecDeque<AudioPacket>> = (0..n).map(|_| VecDeque::new()).collect();
    let mut pre_frames = vec![0u64; n];
    // a source lost (or rejected) whose packets delivered BEFORE the loss are still waiting for the origin: those are placed first, then the placed audio
    // fades out (`source_lost`) - nothing delivered after the loss is ever read
    let mut loss_pending = vec![false; n];
    let mut live = vec![true; n];
    let mut failed = vec![false; n];
    let mut reports: Vec<AudioTrackReport> = feeds
        .iter()
        .map(|f| AudioTrackReport {
            label: f.label(),
            ..AudioTrackReport::default()
        })
        .collect();
    let mut buf = Vec::new();
    let mut finishing_since: Option<Instant> = None;
    let since_origin_ms = |at: Instant| {
        origin.get().map(|o| {
            u64::try_from(at.saturating_duration_since(*o).as_millis()).unwrap_or(u64::MAX)
        })
    };
    let place =
        |placer: &mut Placer, rep: &mut AudioTrackReport, mut p: AudioPacket, o: Instant| {
            let at = p.at.map(|a| ns_since(o, a));
            // a time stamp more than 1 s in the FUTURE is broken (independent review: it would insert a huge silence that the memory bound then writes out
            // at once): the packet is appended untimed and counted as a time stamp error
            if let Some(t) = at
                && t > ns_since(o, Instant::now()) + 1_000_000_000
            {
                p.timestamp_error = true;
            }
            if rep.first_at_ms.is_none()
                && let Some(t) = at
                && t + i128::from(p.frames) * 1_000_000_000 / i128::from(RATE) > 0
            {
                rep.first_at_ms = Some(i64::try_from(t / 1_000_000).unwrap_or(i64::MAX));
            }
            placer.place(p, at);
        };
    loop {
        if ctl.abort.load(Ordering::Relaxed) {
            for f in &mut feeds {
                f.stop();
            }
            break;
        }
        let target = *ctl
            .target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if target.is_some() && finishing_since.is_none() {
            finishing_since = Some(Instant::now());
        }
        let mut got = false;
        for i in 0..n {
            // at most 64 events per source per round: one busy source cannot starve the others
            for _ in 0..64 {
                if !live[i] {
                    break;
                }
                match feeds[i].next(Duration::ZERO) {
                    AudioEvent::Packet(p) => {
                        got = true;
                        if let Err(e) = check_packet(&p) {
                            // the capture handed over something that disagrees with itself: the source is not trusted any more (nothing more of it is
                            // placed, not even what it still has queued)
                            reports[i].rejected_packets += 1;
                            live[i] = false;
                            loss_pending[i] = true;
                            feeds[i].stop();
                            reports[i].lost_reason = Some(e.0);
                            reports[i].lost_at_ms = since_origin_ms(Instant::now());
                            break;
                        }
                        if let Some(o) = origin.get() {
                            while let Some(q) = pre[i].pop_front() {
                                place(&mut placers[i], &mut reports[i], q, *o);
                            }
                            pre_frames[i] = 0;
                            place(&mut placers[i], &mut reports[i], p, *o);
                        } else {
                            pre_frames[i] += u64::from(p.frames);
                            pre[i].push_back(p);
                            while pre_frames[i] > MAX_HELD_FRAMES
                                && let Some(old) = pre[i].pop_front()
                            {
                                pre_frames[i] -= u64::from(old.frames);
                                placers[i].count_warmup(&old);
                            }
                        }
                    }
                    AudioEvent::Lost(why) => {
                        live[i] = false;
                        loss_pending[i] = true;
                        feeds[i].stop();
                        reports[i].lost_reason = Some(why);
                        reports[i].lost_at_ms = since_origin_ms(Instant::now());
                    }
                    AudioEvent::End => live[i] = false,
                    AudioEvent::Idle => break,
                }
            }
        }
        let now = Instant::now();
        if let Some(o) = origin.get() {
            let mut limit = frames_of(now.saturating_duration_since(*o).saturating_sub(HOLD));
            if let Some(t) = target {
                limit = limit.min(t);
            }
            for i in 0..n {
                while let Some(q) = pre[i].pop_front() {
                    place(&mut placers[i], &mut reports[i], q, *o);
                }
                pre_frames[i] = 0;
                if loss_pending[i] {
                    loss_pending[i] = false;
                    placers[i].source_lost();
                }
                let p = &mut placers[i];
                // never more than MAX_HELD_FRAMES in memory, whatever the time stamps say
                let lim = limit.max(p.end().saturating_sub(MAX_HELD_FRAMES));
                let lim = target.map_or(lim, |t| lim.min(t));
                reports[i].max_held_frames = reports[i].max_held_frames.max(p.held_frames());
                let segs = p.take_ready(lim);
                if !failed[i]
                    && let Err(e) = write_segments(&mut files[i], &segs, &mut buf)
                {
                    failed[i] = true;
                    let full = is_full(&e);
                    if full {
                        ctl.disk_full.store(true, Ordering::Relaxed);
                    }
                    let msg = format!(
                        "{}writing captured audio track {i} failed: {e}",
                        if full { "disk full: " } else { "" }
                    );
                    reports[i].fault = Some(msg.clone());
                    ctl.fault
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .get_or_insert(msg);
                }
            }
        }
        if let (Some(t), Some(since)) = (target, finishing_since) {
            let all_there =
                origin.get().is_none() || (0..n).all(|i| !live[i] || placers[i].end() >= t);
            if all_there || since.elapsed() >= FINISH_WAIT {
                for f in &mut feeds {
                    f.stop();
                }
                // what the sources still had queued (bounded: the feeds stop producing)
                for i in 0..n {
                    for _ in 0..100_000 {
                        if !live[i] {
                            break;
                        }
                        match feeds[i].next(Duration::ZERO) {
                            AudioEvent::Packet(p) => {
                                if check_packet(&p).is_err() {
                                    reports[i].rejected_packets += 1;
                                    live[i] = false;
                                    placers[i].source_lost();
                                } else if let Some(o) = origin.get() {
                                    place(&mut placers[i], &mut reports[i], p, *o);
                                } else {
                                    placers[i].count_warmup(&p);
                                }
                            }
                            AudioEvent::Lost(why) => {
                                live[i] = false;
                                placers[i].source_lost();
                                reports[i].lost_reason.get_or_insert(why);
                            }
                            AudioEvent::Idle | AudioEvent::End => break,
                        }
                    }
                    while let Some(q) = pre[i].pop_front() {
                        placers[i].count_warmup(&q);
                    }
                    if loss_pending[i] {
                        loss_pending[i] = false;
                        placers[i].source_lost();
                    }
                    let segs = placers[i].finish(if origin.get().is_some() { t } else { 0 });
                    if !failed[i]
                        && let Err(e) = write_segments(&mut files[i], &segs, &mut buf)
                            .and_then(|()| files[i].flush())
                    {
                        failed[i] = true;
                        let full = is_full(&e);
                        if full {
                            ctl.disk_full.store(true, Ordering::Relaxed);
                        }
                        let msg = format!(
                            "{}writing captured audio track {i} failed: {e}",
                            if full { "disk full: " } else { "" }
                        );
                        reports[i].fault = Some(msg.clone());
                        ctl.fault
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .get_or_insert(msg);
                    }
                }
                break;
            }
        }
        if !got {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    for (i, f) in feeds.iter().enumerate() {
        let r = &mut reports[i];
        r.counters = placers[i].counters;
        r.feed = f.stats();
        r.drift_points = placers[i].drift.points();
        r.drift_ppm = placers[i].drift.ppm(RATE);
        r.timestamp_rms_us = placers[i].drift.residual_rms_us();
        r.placement_events = placers[i].events().to_vec();
        if r.lost_reason.is_none() {
            r.lost_reason.clone_from(&r.feed.lost_reason);
        }
    }
    reports
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkt(frames: u32, pos: u64, fill: i16) -> AudioPacket {
        AudioPacket {
            frames,
            samples: vec![fill; frames as usize * 2],
            device_position: pos,
            ..AudioPacket::default()
        }
    }
    fn ns(frames: i64) -> i128 {
        i128::from(frames) * 1_000_000_000 / 48_000
    }
    fn total(segs: &[Segment]) -> u64 {
        segs.iter().map(Segment::frames).sum()
    }
    /// The track as a flat list of samples (0 for silence) for exact comparisons.
    fn flat(segs: &[Segment]) -> Vec<i16> {
        let mut v = Vec::new();
        for s in segs {
            match s {
                Segment::Data(d) => v.extend_from_slice(d),
                Segment::Silence(n) => v.extend(std::iter::repeat_n(0i16, (*n * 2) as usize)),
            }
        }
        v
    }

    #[test]
    fn contiguous_packets_with_jitter_inside_the_tolerance_are_placed_back_to_back() {
        let mut p = Placer::new(48_000, 96);
        let mut pos = 0u64;
        let jitter = [0i64, 40, -60, 95, -95, 10, 0, 70];
        for (i, j) in jitter.iter().enumerate() {
            p.place(pkt(480, pos, i as i16 + 1), Some(ns(pos as i64 + j)));
            pos += 480;
        }
        let segs = p.finish(pos);
        assert_eq!(total(&segs), pos);
        let c = p.counters;
        assert_eq!(
            (
                c.gap_events,
                c.overlap_events,
                c.tail_pad_frames,
                c.warmup_frames
            ),
            (0, 0, 0, 0)
        );
        assert_eq!(c.max_absorbed_error_frames, 95);
        assert!(c.accounted(), "{c:?}");
        // every packet's samples appear exactly once, in order
        let f = flat(&segs);
        for i in 0..jitter.len() {
            assert!(f[i * 960..(i + 1) * 960].iter().all(|s| *s == i as i16 + 1));
        }
    }

    #[test]
    fn a_missing_packet_becomes_counted_silence_of_exactly_its_length_and_the_next_packet_stays_on_time()
     {
        let mut p = Placer::new(48_000, 96);
        p.place(pkt(480, 0, 1), Some(ns(0)));
        // packet 480..960 is lost
        p.place(pkt(480, 960, 3), Some(ns(960)));
        let segs = p.finish(1440);
        let f = flat(&segs);
        assert!(f[..960].iter().all(|s| *s == 1));
        assert!(f[960..1920].iter().all(|s| *s == 0));
        assert!(f[1920..].iter().all(|s| *s == 3));
        let c = p.counters;
        assert_eq!((c.gap_events, c.gap_silence_frames), (1, 480));
        assert!(c.accounted(), "{c:?}");
    }

    #[test]
    fn an_overlap_beyond_the_tolerance_drops_exactly_the_overlapping_frames() {
        let mut p = Placer::new(48_000, 96);
        p.place(pkt(480, 0, 1), Some(ns(0)));
        // the next packet claims to start 200 frames earlier than the track ends (a fast device clock)
        let mut q = pkt(480, 480, 0);
        for (i, s) in q.samples.iter_mut().enumerate() {
            *s = (i / 2) as i16; // frame index inside the packet
        }
        p.place(q, Some(ns(280)));
        let segs = p.finish(760);
        let f = flat(&segs);
        assert_eq!(f.len(), 760 * 2);
        // the first frame after the first packet is frame 200 of the second packet
        assert_eq!(f[960], 200);
        assert_eq!(f[f.len() - 1], 479);
        let c = p.counters;
        assert_eq!((c.overlap_events, c.overlap_dropped_frames), (1, 200));
        assert!(c.accounted(), "{c:?}");
    }

    #[test]
    fn frames_before_the_origin_are_warm_up_and_a_straddling_packet_is_cut_at_the_origin() {
        let mut p = Placer::new(48_000, 96);
        p.place(pkt(480, 0, 9), Some(ns(-1000)));
        let mut q = pkt(480, 480, 0);
        for (i, s) in q.samples.iter_mut().enumerate() {
            *s = (i / 2) as i16;
        }
        p.place(q, Some(ns(-100)));
        let segs = p.finish(380);
        let f = flat(&segs);
        assert_eq!(f[0], 100);
        let c = p.counters;
        assert_eq!(c.warmup_frames, 580);
        assert_eq!(c.lead_silence_frames, 0);
        assert!(c.accounted(), "{c:?}");
    }

    #[test]
    fn a_source_that_starts_late_gets_lead_silence_and_a_short_one_is_padded_to_the_video_length() {
        let mut p = Placer::new(48_000, 96);
        p.place(pkt(480, 0, 5), Some(ns(4800)));
        let segs = p.finish(9600);
        assert_eq!(total(&segs), 9600);
        let c = p.counters;
        assert_eq!(
            (c.lead_silence_frames, c.placed_frames, c.tail_pad_frames),
            (4800, 480, 4320)
        );
        assert_eq!(c.gap_events, 0);
        assert!(c.accounted(), "{c:?}");
    }

    #[test]
    fn the_first_packet_is_placed_exactly_even_inside_the_tolerance() {
        let mut p = Placer::new(48_000, 96);
        p.place(pkt(480, 0, 3), Some(ns(50)));
        p.place(pkt(480, 480, 3), Some(ns(530)));
        let segs = p.finish(1010);
        let f = flat(&segs);
        assert!(f[..100].iter().all(|s| *s == 0));
        assert_eq!(f[100], 3);
        let c = p.counters;
        assert_eq!(
            (c.lead_silence_frames, c.gap_events, c.placed_frames),
            (50, 0, 960)
        );
        assert!(c.accounted(), "{c:?}");
    }

    #[test]
    fn audio_beyond_the_end_of_the_video_is_counted_not_written_and_later_packets_too() {
        let mut p = Placer::new(48_000, 96);
        for i in 0..4u64 {
            p.place(pkt(480, i * 480, 1), Some(ns((i * 480) as i64)));
        }
        let segs = p.finish(1000);
        assert_eq!(total(&segs), 1000);
        p.place(pkt(480, 1920, 1), Some(ns(1920)));
        let c = p.counters;
        assert_eq!(c.after_end_frames, 920 + 480);
        assert_eq!(c.file_frames, 1000);
        assert!(c.accounted(), "{c:?}");
    }

    #[test]
    fn silent_packets_are_zeros_and_their_data_is_never_needed() {
        let mut p = Placer::new(48_000, 96);
        p.place(pkt(480, 0, 7), Some(ns(0)));
        let silent = AudioPacket {
            frames: 480,
            silent: true,
            device_position: 480,
            ..AudioPacket::default()
        };
        assert!(check_packet(&silent).is_ok());
        p.place(silent, Some(ns(480)));
        p.place(pkt(480, 960, 7), Some(ns(960)));
        let segs = p.finish(1440);
        let f = flat(&segs);
        assert!(f[960..1920].iter().all(|s| *s == 0));
        assert!(f[1920..].iter().all(|s| *s == 7));
        let c = p.counters;
        assert_eq!(
            (c.silent_frames, c.gap_events, c.placed_frames),
            (480, 0, 1440)
        );
        assert!(c.accounted(), "{c:?}");
    }

    #[test]
    fn a_timestamp_error_continues_the_track_and_is_counted() {
        let mut p = Placer::new(48_000, 96);
        p.place(pkt(480, 0, 1), Some(ns(0)));
        let mut q = pkt(480, 480, 2);
        q.timestamp_error = true;
        p.place(q, Some(ns(100_000))); // a wild time stamp that must not be trusted
        let segs = p.finish(960);
        assert_eq!(total(&segs), 960);
        let c = p.counters;
        assert_eq!(
            (c.timestamp_errors, c.untimed_packets, c.gap_events),
            (1, 1, 0)
        );
        assert!(c.accounted(), "{c:?}");
    }

    #[test]
    fn a_drifting_device_clock_stays_within_the_tolerance_through_counted_corrections_and_the_fit_measures_the_drift()
     {
        for ppm in [-500.0f64, -50.0, 0.0, 50.0, 500.0] {
            let mut p = Placer::new(48_000, 96);
            // the device produces 48 kHz in ITS time; in QPC time frame k is recorded at k / (48000 * (1 + ppm/1e6))
            let qpc_rate = 48_000.0 * (1.0 + ppm / 1e6);
            let mut pos = 0u64;
            let mut max_err = 0i64;
            for _ in 0..30_000 {
                let t = (pos as f64 / qpc_rate * 1e9) as i128;
                p.place(pkt(480, pos, 1), Some(t));
                pos += 480;
                // where the track ends vs where the clock says it should
                let should = (pos as f64 / qpc_rate * 48_000.0) as i64;
                max_err = max_err.max((should - p.end() as i64).abs());
            }
            // 300 s of audio
            let target = (pos as f64 / qpc_rate * 48_000.0) as u64;
            let _ = p.finish(target);
            let c = p.counters;
            assert!(c.accounted(), "{ppm}: {c:?}");
            assert!(
                max_err <= 96 + 480,
                "{ppm}: the track left the tolerance: {max_err}"
            );
            let est = p.drift.ppm(48_000).expect("fit");
            assert!((est - ppm).abs() < 1.0, "{ppm}: estimated {est}");
            if ppm == 0.0 {
                assert_eq!((c.gap_events, c.overlap_events), (0, 0));
            } else if ppm > 0.0 {
                // a fast device: more frames than the timeline holds -> drops, about ppm * 300 s worth
                let expected = (ppm.abs() * 1e-6 * 48_000.0 * 300.0) as u64;
                assert!(
                    c.overlap_dropped_frames.abs_diff(expected) <= 200,
                    "{ppm}: {c:?}"
                );
                assert_eq!(c.gap_events, 0);
            } else {
                let expected = (ppm.abs() * 1e-6 * 48_000.0 * 300.0) as u64;
                assert!(
                    c.gap_silence_frames.abs_diff(expected) <= 200,
                    "{ppm}: {c:?}"
                );
                assert_eq!(c.overlap_events, 0);
            }
        }
    }

    #[test]
    fn take_ready_splits_at_the_limit_and_finish_drops_held_silence_beyond_the_target() {
        let mut p = Placer::new(48_000, 96);
        p.place(pkt(480, 0, 1), Some(ns(0)));
        p.place(pkt(480, 2000, 2), Some(ns(2000))); // gap 480..2000
        let a = p.take_ready(300);
        assert_eq!(total(&a), 300);
        let b = p.finish(1000);
        assert_eq!(total(&a) + total(&b), 1000);
        let c = p.counters;
        assert_eq!(c.gap_silence_frames, 520);
        assert_eq!(c.after_end_frames, 480);
        assert!(c.accounted(), "{c:?}");
    }

    #[test]
    fn the_fit_of_a_clean_clock_has_zero_drift_and_tiny_residual() {
        let mut f = DriftFit::default();
        for i in 0..1000u64 {
            f.add(i * 480, ns((i * 480) as i64));
        }
        assert!(f.ppm(48_000).expect("fit").abs() < 0.01);
        assert!(f.residual_rms_us().expect("rms") < 1.0);
    }

    /// A scripted feed: packets with times relative to an origin that the test sets, then an optional loss.
    struct Script {
        events: VecDeque<AudioEvent>,
        stopped: bool,
    }
    impl AudioFeed for Script {
        fn label(&self) -> String {
            "s".into()
        }
        fn begin(&mut self) -> Result<(), RecError> {
            Ok(())
        }
        fn next(&mut self, _t: Duration) -> AudioEvent {
            self.events.pop_front().unwrap_or(if self.stopped {
                AudioEvent::End
            } else {
                AudioEvent::Idle
            })
        }
        fn stop(&mut self) {
            self.stopped = true;
        }
        fn stats(&self) -> AudioFeedStats {
            AudioFeedStats::default()
        }
    }

    fn timed(o: Instant, frame: u64, n: u32, fill: i16) -> AudioEvent {
        AudioEvent::Packet(AudioPacket {
            frames: n,
            samples: vec![fill; n as usize * 2],
            at: Some(o + Duration::from_nanos(frame * 1_000_000_000 / 48_000)),
            device_position: frame,
            ..AudioPacket::default()
        })
    }

    #[test]
    fn the_track_worker_writes_every_track_to_exactly_the_target_and_keeps_a_lost_track_as_silence()
    {
        let origin = std::sync::OnceLock::new();
        let o = Instant::now() - Duration::from_secs(2);
        let _ = origin.set(o);
        // track 0: 1 s of packets; track 1: 0.5 s of packets, then lost
        let a: VecDeque<AudioEvent> = (0..100).map(|k| timed(o, k * 480, 480, 1)).collect();
        let mut b: VecDeque<AudioEvent> = (0..50).map(|k| timed(o, k * 480, 480, 2)).collect();
        b.push_back(AudioEvent::Lost("the source process is not running".into()));
        let feeds: Vec<Box<dyn AudioFeed>> = vec![
            Box::new(Script {
                events: a,
                stopped: false,
            }),
            Box::new(Script {
                events: b,
                stopped: false,
            }),
        ];
        let ctl = TrackControl::default();
        *ctl.target.lock().expect("lock") = Some(48_000);
        let reps = run_tracks(
            feeds,
            vec![Vec::<u8>::new(), Vec::<u8>::new()],
            &origin,
            &ctl,
            DEFAULT_TOLERANCE_FRAMES,
            true,
            DEFAULT_SMOOTHING_FRAMES,
        );
        assert_eq!(reps.len(), 2);
        for r in &reps {
            assert!(r.counters.accounted(), "{r:?}");
            assert_eq!(r.counters.file_frames, 48_000);
        }
        assert_eq!(reps[1].counters.tail_pad_frames, 24_000);
        assert!(
            reps[1]
                .lost_reason
                .as_deref()
                .is_some_and(|w| w.contains("not running"))
        );
        assert!(reps[0].lost_reason.is_none());
        assert!(ctl.fault.lock().expect("lock").is_none());
    }

    #[test]
    fn the_track_worker_bounds_the_pre_roll_before_the_origin_exists_and_a_write_error_is_reported()
    {
        // no origin ever: every packet is warm-up, bounded to MAX_HELD_FRAMES in memory
        let origin = std::sync::OnceLock::new();
        let now = Instant::now();
        let events: VecDeque<AudioEvent> = (0..1000).map(|k| timed(now, k * 480, 480, 1)).collect();
        let feeds: Vec<Box<dyn AudioFeed>> = vec![Box::new(Script {
            events,
            stopped: false,
        })];
        let ctl = TrackControl::default();
        *ctl.target.lock().expect("lock") = Some(1000);
        let reps = run_tracks(
            feeds,
            vec![Vec::<u8>::new()],
            &origin,
            &ctl,
            DEFAULT_TOLERANCE_FRAMES,
            true,
            DEFAULT_SMOOTHING_FRAMES,
        );
        assert_eq!(reps[0].counters.warmup_frames, 480_000);
        assert_eq!(reps[0].counters.file_frames, 0);
        assert!(reps[0].counters.accounted());
        // a sink that fails: the fault is reported as "disk full" and the recorder is told
        struct Full;
        impl std::io::Write for Full {
            fn write(&mut self, _b: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let origin = std::sync::OnceLock::new();
        let o = Instant::now() - Duration::from_secs(2);
        let _ = origin.set(o);
        let events: VecDeque<AudioEvent> = (0..100).map(|k| timed(o, k * 480, 480, 1)).collect();
        let feeds: Vec<Box<dyn AudioFeed>> = vec![Box::new(Script {
            events,
            stopped: false,
        })];
        let ctl = TrackControl::default();
        *ctl.target.lock().expect("lock") = Some(48_000);
        let reps = run_tracks(
            feeds,
            vec![Full],
            &origin,
            &ctl,
            DEFAULT_TOLERANCE_FRAMES,
            true,
            DEFAULT_SMOOTHING_FRAMES,
        );
        assert!(
            reps[0]
                .fault
                .as_deref()
                .is_some_and(|f| f.starts_with("disk full"))
        );
        assert!(ctl.disk_full.load(std::sync::atomic::Ordering::Relaxed));
    }

    #[test]
    fn a_track_written_beyond_a_shorter_video_is_cut_back_and_counted() {
        let mut p = Placer::new(48_000, 96);
        for k in 0..10u64 {
            p.place(
                pkt(480, k * 480, 1),
                Some(ns(i64::try_from(k * 480).unwrap_or(0))),
            );
        }
        // 4800 frames placed, all written; the video then ends at 3000 frames
        let w = p.take_ready(4800);
        assert_eq!(total(&w), 4800);
        let rest = p.finish(3000);
        assert!(rest.is_empty());
        assert_eq!(p.counters.trimmed_frames, 1800);
        assert_eq!(p.counters.file_frames, 3000);
        assert!(p.counters.accounted(), "{:?}", p.counters);
    }

    #[test]
    fn an_inconsistent_packet_is_refused() {
        let bad = AudioPacket {
            frames: 10,
            samples: vec![0; 5],
            ..AudioPacket::default()
        };
        assert!(check_packet(&bad).is_err());
    }

    // ---------------------------------------------------------------- drift correction (Task 030), deterministic, simulated clocks only

    use crate::audio_sim::{SimSource, SimSpec};

    #[derive(Debug, Default)]
    struct SimRun {
        counters: TrackCounters,
        /// gap + overlap events after the warm-up
        events_after_warm: u64,
        /// largest |expected start - track end| (frames) after the warm-up, and at the end
        max_err_after_warm: f64,
        final_err: f64,
        /// signal-to-residual ratio of the last second against a pure tone of the expected frequency (dB)
        snr_db: f64,
        /// largest jump between neighbouring samples of channel 0 (absolute)
        max_step: f64,
        lead: u64,
        held_max: u64,
        out_hash: u64,
    }

    fn sim_run(spec: SimSpec, secs: f64, correct: bool, warm_s: f64, offset_ms: u64) -> SimRun {
        let r = sim_run_inner(spec.clone(), secs, correct, warm_s, offset_ms);
        // the evidence of the report (cargo test -- --nocapture): measured values, never asserted beyond the test's own criteria
        eprintln!(
            "DRIFT-EVIDENCE ppm={} vary={} jitter_us={} secs={secs} correct={correct} events_after_warm={} max_err_after_warm_frames={:.1} final_err_frames={:.1} snr_db={:.1} max_step={:.0} natural_step={:.0} added={} removed={} engagements={} resets={} max_ppm={:.1} held_max={}",
            spec.ppm,
            spec.vary_ppm,
            spec.jitter_us,
            r.events_after_warm,
            r.max_err_after_warm,
            r.final_err,
            r.snr_db,
            r.max_step,
            natural_step(spec.hz),
            r.counters.correction_added_frames,
            r.counters.correction_removed_frames,
            r.counters.correction_engagements,
            r.counters.correction_resets,
            r.counters.correction_max_abs_mppm as f64 / 1000.0,
            r.held_max
        );
        r
    }

    fn sim_run_inner(
        spec: SimSpec,
        secs: f64,
        correct: bool,
        warm_s: f64,
        offset_ms: u64,
    ) -> SimRun {
        let hz = spec.hz;
        let mut src = SimSource::new(spec, 0);
        let mut pl = if correct {
            Placer::with_drift_correction(RATE, DEFAULT_TOLERANCE_FRAMES)
        } else {
            Placer::new(RATE, DEFAULT_TOLERANCE_FRAMES)
        };
        let off = i128::from(offset_ms) * 1_000_000;
        let mut r = SimRun::default();
        let mut warm_events: Option<u64> = None;
        let mut prev: Option<i16> = None;
        let mut tail: VecDeque<i16> = VecDeque::new();
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mut consume = |segs: Vec<Segment>, r: &mut SimRun| {
            for sg in segs {
                let ch0: Vec<i16> = match sg {
                    Segment::Data(v) => v.iter().step_by(2).copied().collect(),
                    Segment::Silence(n) => vec![0; n as usize],
                };
                for x in ch0 {
                    if let Some(p) = prev {
                        r.max_step = r.max_step.max((f64::from(x) - f64::from(p)).abs());
                    }
                    prev = Some(x);
                    hash = (hash ^ (x as u16 as u64)).wrapping_mul(0x100_0000_01b3);
                    tail.push_back(x);
                    if tail.len() > RATE as usize {
                        tail.pop_front();
                    }
                }
            }
        };
        let mut last_true = 0.0;
        while src.next_time_ns() < secs * 1e9 {
            let t_true = src.next_time_ns();
            last_true = t_true;
            let (p, at) = src.packet();
            let at = at.map(|a| a.round() as i128 + off);
            if let Some(a) = at
                && !p.timestamp_error
                && pl.end() > 0
            {
                let e = (a * i128::from(RATE) + 500_000_000).div_euclid(1_000_000_000);
                let err = (e - i128::from(pl.end())) as f64;
                if t_true >= warm_s * 1e9 {
                    r.max_err_after_warm = r.max_err_after_warm.max(err.abs());
                    warm_events.get_or_insert(pl.counters.gap_events + pl.counters.overlap_events);
                }
                r.final_err = err;
            }
            pl.place(p, at);
            r.held_max = r.held_max.max(pl.held_frames());
            let limit = pl.end().saturating_sub(RATE as u64 / 2);
            let segs = pl.take_ready(limit);
            consume(segs, &mut r);
        }
        let target = ((last_true + off as f64) * f64::from(RATE) / 1e9) as u64;
        let segs = pl.finish(target);
        consume(segs, &mut r);
        r.counters = pl.counters;
        r.lead = pl.counters.lead_silence_frames;
        r.events_after_warm = (pl.counters.gap_events + pl.counters.overlap_events)
            - warm_events.unwrap_or(pl.counters.gap_events + pl.counters.overlap_events);
        r.out_hash = hash;
        // the last second before the padded end: fit a sine of the frequency the source has in true time (the frequency scan finds it within 0.01 Hz)
        let v: Vec<f64> = tail.iter().map(|x| f64::from(*x)).collect();
        let v = &v[v.len().saturating_sub(24_000 + 4800)..v.len().saturating_sub(4800)];
        // search of the frequency in three steps (10, 0.5 and 0.02 ppm): a 1 ppm error of the model alone would limit the ratio to about 55 dB
        let mut best = 0.0f64;
        for (span, step) in [(300.0, 10.0), (10.0, 0.5), (0.5, 0.02)] {
            let centre = best;
            let k = (span / step) as i32;
            best = (-k..=k)
                .map(|i| centre + f64::from(i) * step)
                .map(|ppm| (sine_snr(v, hz * (1.0 + ppm * 1e-6)), ppm))
                .fold((f64::MIN, 0.0), |a, b| if b.0 > a.0 { b } else { a })
                .1;
        }
        r.snr_db = sine_snr(v, hz * (1.0 + best * 1e-6));
        r
    }

    /// Least-squares fit of a + b sin + c cos at `hz`: signal energy over residual energy, dB.
    fn sine_snr(v: &[f64], hz: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * hz / f64::from(RATE);
        let (mut ss, mut cc, mut sc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        for (i, y) in v.iter().enumerate() {
            let (s, c) = (w * i as f64).sin_cos();
            let y = y - mean;
            ss += s * s;
            cc += c * c;
            sc += s * c;
            ys += y * s;
            yc += y * c;
        }
        let d = ss * cc - sc * sc;
        let b = (ys * cc - yc * sc) / d;
        let c = (yc * ss - ys * sc) / d;
        let (mut sig, mut res) = (0.0, 0.0);
        for (i, y) in v.iter().enumerate() {
            let (s, cs) = (w * i as f64).sin_cos();
            let f = b * s + c * cs;
            sig += f * f;
            res += (y - mean - f).powi(2);
        }
        10.0 * (sig / res.max(1e-9)).log10()
    }

    fn spec(ppm: f64) -> SimSpec {
        SimSpec {
            ppm,
            hz: 1500.0,
            jitter_us: 200,
            ..SimSpec::default()
        }
    }

    /// Largest step of a clean tone of `hz` at -30 dBFS between neighbouring samples.
    fn natural_step(hz: f64) -> f64 {
        10f64.powf(-30.0 / 20.0)
            * 32767.0
            * 2.0
            * (std::f64::consts::PI * hz / f64::from(RATE)).sin()
    }

    #[test]
    fn drift_correction_keeps_the_track_on_the_timeline_without_jumps_at_plus_minus_50_100_250_ppm()
    {
        for ppm in [-250.0, -100.0, -50.0, 50.0, 100.0, 250.0] {
            let secs = 240.0;
            let r = sim_run(spec(ppm), secs, true, 60.0, 0);
            let c = r.counters;
            assert!(c.accounted(), "{ppm}: {c:?}");
            assert_eq!(
                r.events_after_warm, 0,
                "{ppm}: placement events after 60 s: {r:?}"
            );
            assert!(r.max_err_after_warm <= 48.0, "{ppm}: {r:?}");
            assert!(c.correction_engagements >= 1, "{ppm}: {c:?}");
            // net frames removed = what the faster clock delivered beyond the timeline (from the engagement on): within 5 % + 1 s of drift
            let net = c.correction_removed_frames as f64 - c.correction_added_frames as f64;
            let ideal = ppm * 1e-6 * f64::from(RATE) * secs;
            assert!(
                (net - ideal).abs()
                    <= 0.05 * ideal.abs() + ppm.abs() * 1e-6 * f64::from(RATE) * 30.0,
                "{ppm}: net {net} vs ideal {ideal}"
            );
            assert!(r.snr_db >= 60.0, "{ppm}: SNR {} dB", r.snr_db);
            assert!(
                r.max_step <= 1.2 * natural_step(1500.0) + 1.0,
                "{ppm}: a jump of {} (natural {})",
                r.max_step,
                natural_step(1500.0)
            );
            assert!(c.correction_max_abs_mppm <= (CORRECTION_MAX_PPM * 1000.0) as u64);
            assert_eq!(c.correction_clipped_samples, 0);
            assert!(r.held_max <= MAX_HELD_FRAMES);
        }
    }

    #[test]
    fn without_drift_the_correction_never_engages_and_the_track_is_bit_exact() {
        let a = sim_run(spec(0.0), 120.0, true, 30.0, 0);
        let b = sim_run(spec(0.0), 120.0, false, 30.0, 0);
        assert_eq!(a.counters.correction_engagements, 0);
        assert_eq!(a.counters.correction_packets, 0);
        assert_eq!(
            (
                a.counters.correction_added_frames,
                a.counters.correction_removed_frames
            ),
            (0, 0)
        );
        assert_eq!(a.out_hash, b.out_hash, "pass-through must be bit-exact");
        assert_eq!(a.events_after_warm, 0);
        // 10 ppm (below the engagement threshold): placement alone, no resampling
        let c = sim_run(spec(10.0), 120.0, true, 30.0, 0);
        assert_eq!(c.counters.correction_packets, 0);
        assert!(c.counters.accounted());
    }

    #[test]
    fn placement_alone_corrects_250_ppm_only_by_counted_jumps_of_the_waveform() {
        // the evidence for the correction: the same source without it
        let r = sim_run(spec(250.0), 240.0, false, 60.0, 0);
        assert!(r.counters.accounted());
        assert!(
            r.events_after_warm >= 10,
            "250 ppm = 12 frames/s: a 96-frame correction about every 8 s: {r:?}"
        );
        assert!(
            r.max_step > 2.0 * natural_step(1500.0),
            "each correction is a jump of the waveform: {} vs {}",
            r.max_step,
            natural_step(1500.0)
        );
    }

    #[test]
    fn a_long_virtual_timeline_at_250_ppm_stays_aligned_and_bounded() {
        // one hour of a simulated source (fully synthetic; no real run is longer than 300 s)
        let r = sim_run(spec(250.0), 3600.0, true, 60.0, 0);
        let c = r.counters;
        assert!(c.accounted(), "{c:?}");
        assert_eq!(r.events_after_warm, 0, "{r:?}");
        assert!(
            r.max_err_after_warm <= 48.0 && r.final_err.abs() <= 24.0,
            "{r:?}"
        );
        assert!(r.held_max <= MAX_HELD_FRAMES);
        assert!(r.snr_db >= 60.0, "SNR {}", r.snr_db);
    }

    #[test]
    fn a_variable_drift_is_followed() {
        let r = sim_run(
            SimSpec {
                vary_ppm: 150.0,
                vary_period_s: 120.0,
                ..spec(0.0)
            },
            600.0,
            true,
            60.0,
            0,
        );
        assert!(r.counters.accounted());
        assert!(r.events_after_warm <= 2, "{r:?}");
        assert!(
            r.max_err_after_warm <= f64::from(DEFAULT_TOLERANCE_FRAMES as u32),
            "{r:?}"
        );
        assert!(r.counters.correction_engagements >= 1);
    }

    #[test]
    fn a_sudden_discontinuity_is_one_counted_gap_and_the_correction_starts_over() {
        let sp = spec(100.0);
        // drive the discontinuity directly on the generator: 50 ms of source frames never delivered at 120 s
        let mut src = SimSource::new(sp, 0);
        let mut pl = Placer::with_drift_correction(RATE, DEFAULT_TOLERANCE_FRAMES);
        let mut done = false;
        let mut max_err_late = 0.0f64;
        while src.next_time_ns() < 300e9 {
            if !done && src.next_time_ns() >= 120e9 {
                src.skip_ms(50);
                done = true;
            }
            let t_true = src.next_time_ns();
            let (p, at) = src.packet();
            let at = at.map(|a| a.round() as i128);
            if let Some(a) = at
                && t_true >= 200e9
            {
                let e = (a * i128::from(RATE) + 500_000_000).div_euclid(1_000_000_000);
                max_err_late = max_err_late.max((e - i128::from(pl.end())).abs() as f64);
            }
            pl.place(p, at);
            let l = pl.end().saturating_sub(24_000);
            let _ = pl.take_ready(l);
        }
        let _ = pl.finish(pl.end());
        let c = pl.counters;
        assert!(c.accounted(), "{c:?}");
        assert_eq!(c.gap_events, 1, "{c:?}");
        // 50 ms at 100 ppm, give or take the resampler latency
        assert!((c.gap_silence_frames as i64 - 2400).abs() <= 8, "{c:?}");
        assert!(
            c.correction_resets >= 1 && c.correction_engagements >= 2,
            "resets {} engagements {}",
            c.correction_resets,
            c.correction_engagements
        );
        assert!(max_err_late <= 48.0, "{max_err_late}");
    }

    #[test]
    fn unreliable_time_stamps_neither_break_the_accounting_nor_drive_the_correction_out_of_its_range()
     {
        // jitter of +-1.5 ms (inside the tolerance): the fit still converges
        let r = sim_run(
            SimSpec {
                jitter_us: 1500,
                ..spec(250.0)
            },
            240.0,
            true,
            90.0,
            0,
        );
        assert!(r.counters.accounted());
        assert_eq!(r.events_after_warm, 0, "{r:?}");
        assert!(r.counters.correction_max_abs_mppm <= 1_000_000);
        // flagged and missing time stamps: the packets continue the track, the fit ignores them
        let mut src = SimSource::new(spec(250.0), 0);
        let mut pl = Placer::with_drift_correction(RATE, DEFAULT_TOLERANCE_FRAMES);
        while src.next_time_ns() < 120e9 {
            let t = src.next_time_ns();
            if (60e9..60.5e9).contains(&t) {
                src.set_untimed(10);
                src.set_timestamp_error(10);
            }
            let (p, at) = src.packet();
            pl.place(p, at.map(|a| a.round() as i128));
            let l = pl.end().saturating_sub(24_000);
            let _ = pl.take_ready(l);
        }
        let _ = pl.finish(pl.end());
        assert!(pl.counters.accounted(), "{:?}", pl.counters);
        assert!(pl.counters.untimed_packets >= 10 && pl.counters.timestamp_errors >= 10);
        assert_eq!(
            pl.counters.gap_events + pl.counters.overlap_events,
            0,
            "{:?}",
            pl.counters
        );
        // a source 2000 ppm off: beyond the range - left to placement, counted, never resampled by more than the bound
        let r = sim_run(spec(2000.0), 60.0, true, 30.0, 0);
        assert!(r.counters.accounted());
        assert!(
            r.counters.correction_out_of_range_packets > 0,
            "{:?}",
            r.counters
        );
        assert_eq!(r.counters.correction_packets, 0);
    }

    #[test]
    fn isolated_time_stamp_outliers_neither_reset_the_fit_nor_stop_the_correction() {
        // review of Task 030: one packet 3 ms late every 5 s (a late scheduling of the capture) must not throw the fit away each time
        let mut src = SimSource::new(spec(250.0), 0);
        let mut pl = Placer::with_drift_correction(RATE, DEFAULT_TOLERANCE_FRAMES);
        let mut k = 0u64;
        while src.next_time_ns() < 240e9 {
            let t = src.next_time_ns();
            let (p, at) = src.packet();
            k += 1;
            let late = t > 10e9 && k.is_multiple_of(500);
            pl.place(
                p,
                at.map(|a| a.round() as i128 + if late { 3_000_000 } else { 0 }),
            );
            let l = pl.end().saturating_sub(24_000);
            let _ = pl.take_ready(l);
        }
        let _ = pl.finish(pl.end());
        let c = pl.counters;
        assert!(c.accounted(), "{c:?}");
        assert!(c.correction_outliers >= 40, "{c:?}");
        assert_eq!(c.correction_resets, 0, "{c:?}");
        assert_eq!(c.correction_engagements, 1, "{c:?}");
        // the correction stays engaged at the rate of the source (the outliers themselves are still placement events of the placer)
        assert!(
            (c.correction_last_mppm as f64 / 1000.0 - 250.0).abs() <= 25.0,
            "{c:?}"
        );
    }

    #[test]
    fn a_release_of_the_correction_emits_the_frames_the_resampler_held_and_never_skips_audio() {
        // review of Task 030: switching from resampling to pass-through must continue the waveform
        let tone = |i: usize| -> [i16; 2] {
            let v = (10f64.powf(-30.0 / 20.0)
                * 32767.0
                * (2.0 * std::f64::consts::PI * 1500.0 * i as f64 / f64::from(RATE)).sin())
            .round() as i16;
            [v, v]
        };
        let n = 480;
        for step in [1.0 + 250e-6, 1.0 - 250e-6, 1.0 + 1000e-6] {
            let mut rs = Resampler::default();
            let mut out: Vec<i16> = Vec::new();
            let mut transitions = 0;
            for k in 0..40usize {
                let packet: Vec<i16> = (0..n).flat_map(|i| tone(k * n + i)).collect();
                if k < 20 {
                    out.extend(rs.run(Some(&packet), n, step).0);
                } else if let Some((t, _)) = rs.pass(Some(&packet), n) {
                    transitions += 1;
                    // the transition ends on the grid: its last two frames are the packet's own
                    assert_eq!(&t[t.len() - 4..], &packet[2 * n - 4..], "{step}");
                    out.extend(t);
                } else {
                    out.extend_from_slice(&packet);
                }
            }
            assert_eq!(transitions, 1, "{step}");
            let ch0: Vec<f64> = out.iter().step_by(2).map(|x| f64::from(*x)).collect();
            let max_step = ch0
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f64::max);
            assert!(
                max_step <= 1.2 * natural_step(1500.0) + 1.0,
                "{step}: a jump of {max_step}"
            );
            // nothing skipped: the output is the resampled half plus the untouched half, within one frame (the transition rounds its count)
            let ideal = 20.0 * n as f64 / step + 20.0 * n as f64;
            assert!(
                (ch0.len() as f64 - ideal).abs() <= 1.0,
                "{step}: {} vs {ideal}",
                ch0.len()
            );
            // and the untouched half is bit-exact: the last packet is the input itself
            let last: Vec<i16> = (0..n).flat_map(|i| tone(39 * n + i)).collect();
            assert_eq!(&out[out.len() - 2 * n..], &last[..], "{step}");
        }
        // a silent packet right after the release is the transition: data (the tone owed from before, then zeros), counted once
        let mut pl = Placer::with_drift_correction(RATE, DEFAULT_TOLERANCE_FRAMES);
        let c = pl.correction.as_mut().unwrap();
        let packet: Vec<i16> = (0..n).flat_map(tone).collect();
        let _ = c.rs.run(Some(&packet), n, 1.0 + 250e-6);
        let p = AudioPacket {
            frames: n as u32,
            samples: Vec::new(),
            silent: true,
            at: None,
            device_position: n as u64,
            discontinuity: false,
            timestamp_error: false,
        };
        let q = pl.correct(p, None, None);
        assert!(!q.silent && q.samples.len() == 2 * q.frames as usize);
        assert!((q.frames as usize).abs_diff(n) <= 2, "{}", q.frames);
        assert!(
            q.samples[..4].iter().any(|x| *x != 0),
            "the owed tone comes first"
        );
        assert!(q.samples[2 * 8..].iter().all(|x| *x == 0));
        assert_eq!(pl.counters.correction_release_packets, 1);
    }

    #[test]
    fn a_late_source_keeps_its_exact_start_offset_and_only_its_rate_is_corrected() {
        let r = sim_run(spec(-100.0), 180.0, true, 60.0, 3000);
        // exactly at the time stamp of the first packet, which carries the simulated jitter (+-200 us = +-9.6 frames)
        assert!(
            r.lead.abs_diff(3 * u64::from(RATE)) <= 10,
            "the start offset is placed exactly, never resampled away: {}",
            r.lead
        );
        assert!(r.counters.accounted());
        assert_eq!(r.events_after_warm, 0, "{r:?}");
        assert!(r.counters.correction_added_frames > r.counters.correction_removed_frames);
    }
}

/// Task 031 (L-240): placement smoothing. Every case compares a smoothed track with the same packets placed without smoothing: frame counts, positions and
/// the accounting identities must be identical, samples may differ only inside the ramps of a placement event, and nothing outside the track's own
/// placed (or overlap-dropped) frames may appear.
#[cfg(test)]
mod smoothing_tests {
    use super::*;

    const L: u64 = DEFAULT_SMOOTHING_FRAMES;

    /// A stereo tone (left, right = `right_sign` * left) at source frame `s`.
    fn tone(s: u64, hz: f64, amp: f64, right_sign: i16) -> [i16; 2] {
        let v =
            (amp * (2.0 * std::f64::consts::PI * hz * s as f64 / 48_000.0).sin()).round() as i16;
        [v, v.saturating_mul(right_sign)]
    }

    /// A packet of the continuous source stream starting at source frame `s`.
    fn stream_pkt(s: u64, n: u32, f: &dyn Fn(u64) -> [i16; 2]) -> AudioPacket {
        let samples = (0..u64::from(n)).flat_map(|k| f(s + k)).collect();
        AudioPacket {
            frames: n,
            samples,
            device_position: s,
            ..AudioPacket::default()
        }
    }

    fn ns(frames: i64) -> i128 {
        i128::from(frames) * 1_000_000_000 / 48_000
    }

    /// Places `count` packets of 480 frames of the stream `f`; packet k is stamped at its stream position + `offset(k)` frames. Returns the finished
    /// track (target = `target` frames) and the placer.
    fn run(
        pl: Placer,
        count: u64,
        offset: &dyn Fn(u64) -> i64,
        f: &dyn Fn(u64) -> [i16; 2],
        target: u64,
    ) -> (Vec<i16>, Placer) {
        let mut pl = pl;
        let mut out = Vec::new();
        for k in 0..count {
            let s = k * 480;
            pl.place(stream_pkt(s, 480, f), Some(ns(s as i64 + offset(k))));
            let lim = pl.end().saturating_sub(24_000);
            for seg in pl.take_ready(lim) {
                push_seg(&mut out, seg);
            }
        }
        for seg in pl.finish(target) {
            push_seg(&mut out, seg);
        }
        (out, pl)
    }

    fn push_seg(out: &mut Vec<i16>, s: Segment) {
        match s {
            Segment::Data(d) => out.extend_from_slice(&d),
            Segment::Silence(n) => out.extend(std::iter::repeat_n(0i16, (n * 2) as usize)),
        }
    }

    fn plain() -> Placer {
        Placer::new(RATE, DEFAULT_TOLERANCE_FRAMES)
    }
    fn smooth() -> Placer {
        Placer::new(RATE, DEFAULT_TOLERANCE_FRAMES).with_smoothing(L)
    }

    /// Frames (indices) where two tracks differ.
    fn differing_frames(a: &[i16], b: &[i16]) -> Vec<u64> {
        a.as_chunks::<2>()
            .0
            .iter()
            .zip(b.as_chunks::<2>().0)
            .enumerate()
            .filter(|(_, (x, y))| x != y)
            .map(|(i, _)| i as u64)
            .collect()
    }

    fn counts_equal(a: &TrackCounters, b: &TrackCounters) -> bool {
        (
            a.delivered_frames,
            a.placed_frames,
            a.gap_silence_frames,
            a.gap_events,
            a.overlap_dropped_frames,
            a.overlap_events,
            a.file_frames,
            a.tail_pad_frames,
        ) == (
            b.delivered_frames,
            b.placed_frames,
            b.gap_silence_frames,
            b.gap_events,
            b.overlap_dropped_frames,
            b.overlap_events,
            b.file_frames,
            b.tail_pad_frames,
        )
    }

    /// The largest difference between neighbouring frames of either channel.
    fn max_step(v: &[i16]) -> i32 {
        v.as_chunks::<2>()
            .0
            .windows(2)
            .map(|w| {
                (i32::from(w[1][0]) - i32::from(w[0][0]))
                    .abs()
                    .max((i32::from(w[1][1]) - i32::from(w[0][1])).abs())
            })
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn without_a_placement_event_the_smoothed_track_is_bit_exact() {
        let f = |s| tone(s, 1370.0, 9000.0, 1);
        let (a, pa) = run(plain(), 200, &|_| 0, &f, 96_000);
        let (b, pb) = run(smooth(), 200, &|_| 0, &f, 96_000);
        assert_eq!(a, b);
        assert_eq!(pa.counters, pb.counters);
        assert!(pb.events().is_empty());
        // also with the drift correction engaged (the resampled packets themselves are not placement events)
        let fast = |k: u64| -((k * 480) as f64 * 250e-6).round() as i64;
        let (c, pc) = run(
            Placer::with_drift_correction(RATE, DEFAULT_TOLERANCE_FRAMES),
            1000,
            &fast,
            &f,
            480_000,
        );
        let (d, pd) = run(
            Placer::with_drift_correction(RATE, DEFAULT_TOLERANCE_FRAMES).with_smoothing(L),
            1000,
            &fast,
            &f,
            480_000,
        );
        // the correction absorbs 250 ppm without a placement event (unconditional: a run with an event would not test this case)
        assert_eq!(
            pc.counters.gap_events + pc.counters.overlap_events,
            0,
            "{:?}",
            pc.counters
        );
        assert_eq!(
            pd.counters.gap_events + pd.counters.overlap_events,
            0,
            "{:?}",
            pd.counters
        );
        assert!(
            pd.counters.correction_packets > 0,
            "the correction must be engaged in this case"
        );
        assert_eq!(c, d, "no event: the corrected track must not change");
        assert_eq!(pd.counters.smoothing_frames, 0);
        assert!(pd.counters.accounted());
    }

    #[test]
    fn a_gap_of_any_size_fades_out_and_in_only_around_itself_and_keeps_every_count() {
        let f = |s| tone(s, 523.0, 9000.0, 1); // not a divisor of the packet grid: the plain cut does not fall on a zero crossing
        for gap in [97i64, 150, 480, 2400] {
            // packet 40 onwards is stamped `gap` frames later: one gap event
            let off = move |k: u64| if k >= 40 { gap } else { 0 };
            let (a, pa) = run(plain(), 100, &off, &f, 48_000);
            let (b, pb) = run(smooth(), 100, &off, &f, 48_000);
            assert!(
                counts_equal(&pa.counters, &pb.counters),
                "gap {gap}: {:?} vs {:?}",
                pa.counters,
                pb.counters
            );
            assert!(pb.counters.accounted());
            assert_eq!(
                (
                    pb.counters.gap_events,
                    pb.counters.smoothing_fade_outs,
                    pb.counters.smoothing_fade_ins
                ),
                (1, 1, 1)
            );
            let at = 40 * 480;
            let diff = differing_frames(&a, &b);
            assert!(!diff.is_empty());
            // only the L frames before the gap and the L frames after it changed; the gap itself is the same silence
            assert!(
                diff.iter().all(|i| (at - L..at).contains(i)
                    || (at + gap as u64..at + gap as u64 + L).contains(i)),
                "gap {gap}"
            );
            assert!(
                b[(at * 2) as usize..((at + gap as u64) * 2) as usize]
                    .iter()
                    .all(|s| *s == 0)
            );
            // the edges are continuous: the largest step is the tone's own (no cut)
            assert!(
                max_step(&b) <= max_step(&a[..(at * 2) as usize]) + 100,
                "gap {gap}: step {} vs {}",
                max_step(&b),
                max_step(&a)
            );
            assert!(
                max_step(&a) > max_step(&a[..(at * 2) as usize]) + 100,
                "control: the plain gap cuts, gap {gap}"
            );
            let ev = pb.events();
            assert_eq!(ev.len(), 1);
            assert_eq!(
                (
                    ev[0].kind,
                    ev[0].at_frame,
                    ev[0].frames,
                    ev[0].smoothed_frames
                ),
                (PlacementEventKind::Gap, at, gap as u64, 2 * L)
            );
        }
    }

    #[test]
    fn an_overlap_of_any_size_crossfades_with_the_same_stream_and_keeps_every_count() {
        let f = |s| tone(s, 1373.0, 9000.0, 1); // off the packet grid: the plain splice never lands on a zero crossing
        for drop in [97i64, 150, 480, 2400] {
            let off = move |k: u64| if k >= 40 { -drop } else { 0 };
            let (a, pa) = run(plain(), 100, &off, &f, 40_000);
            let (b, pb) = run(smooth(), 100, &off, &f, 40_000);
            assert!(counts_equal(&pa.counters, &pb.counters), "drop {drop}");
            assert!(pb.counters.accounted());
            // an overlap longer than a packet drops whole packets first (one event each); every event crossfades towards the newest dropped frames, so
            // the window always ends on the frames that precede the next placed frame in the source stream
            assert_eq!(
                pb.counters.overlap_events,
                (drop as u64).div_ceil(480).max(1)
            );
            assert_eq!(pb.counters.smoothing_crossfades, pb.counters.overlap_events);
            let at = 40 * 480; // the splice: the end of the placed track when packet 40 arrives (its first `drop` frames are dropped)
            let diff = differing_frames(&a, &b);
            assert!(
                diff.iter().all(|i| (at - L..at).contains(i)),
                "drop {drop}: only the L placed frames before the splice change"
            );
            assert!(
                max_step(&b) <= max_step(&a[..(at * 2) as usize]) + 100,
                "drop {drop}: step {} (plain {})",
                max_step(&b),
                max_step(&a)
            );
            assert!(
                max_step(&a) > max_step(&a[..(at * 2) as usize]) + 100,
                "the plain splice should jump (control), drop {drop}"
            );
            assert_eq!(pb.events()[0].kind, PlacementEventKind::Overlap);
        }
    }

    #[test]
    fn crossfades_and_fades_never_exceed_their_inputs_impulses_are_not_amplified_and_opposite_phase_channels_stay_opposite()
     {
        // full-scale square stream (the hardest case for a crossfade: the two inputs are of opposite sign) with right = -left
        let sq = |s: u64| {
            let v = if (s / 7).is_multiple_of(2) {
                i16::MAX
            } else {
                -i16::MAX
            };
            [v, v.saturating_neg()]
        };
        let off = |k: u64| match k {
            0..=19 => 0,
            20..=39 => -151,
            40..=59 => -151 + 333,
            _ => -151 + 333 - 2400,
        };
        let (b, pb) = run(smooth(), 100, &off, &sq, 40_000);
        assert!(pb.counters.accounted());
        assert_eq!(pb.counters.correction_clipped_samples, 0);
        assert!(
            b.iter()
                .all(|s| s.unsigned_abs() <= i16::MAX.unsigned_abs())
        );
        for fr in b.as_chunks::<2>().0 {
            assert!(
                (i32::from(fr[0]) + i32::from(fr[1])).abs() <= 1,
                "opposite-phase channels must stay opposite: {fr:?}"
            );
        }
        // an impulse in the frames an overlap drops is never louder in the result than in its source
        let imp = |s: u64| {
            if s == 40 * 480 + 50 {
                [20_000, -20_000]
            } else {
                [0, 0]
            }
        };
        let (c, pc) = run(
            smooth(),
            80,
            &|k| if k >= 40 { -480 } else { 0 },
            &imp,
            30_000,
        );
        assert!(pc.counters.accounted());
        // the plain track never contains the dropped impulse; the smoothed one only inside the crossfade window, scaled by the ramp gain (< 1) of its
        // window frame: frame 50 of the window crossfades with stream frame 40 * 480 + 50 (the drop is 480 frames)
        let (a, _) = run(
            plain(),
            80,
            &|k| if k >= 40 { -480 } else { 0 },
            &imp,
            30_000,
        );
        assert!(a.iter().all(|s| *s == 0));
        let nz: Vec<u64> = differing_frames(&a, &c);
        let at = 40 * 480 - L + 50;
        assert_eq!(nz, vec![at]);
        let want = (20_000.0 * ramp_gain(50, L)).round() as i16;
        assert_eq!(c[(at * 2) as usize], want);
        assert_eq!(c[(at * 2 + 1) as usize], -want);
        assert!(want > 0 && want < 20_000);
    }

    #[test]
    fn several_events_are_each_smoothed_logged_and_accounted() {
        let f = |s| tone(s, 830.0, 6000.0, 1);
        // a slow then a fast clock: gaps, then overlaps
        let off = |k: u64| {
            if k < 200 {
                (k * 8 / 5) as i64
            } else {
                320 - ((k - 200) * 8 / 5) as i64
            }
        };
        let (a, pa) = run(plain(), 400, &off, &f, 180_000);
        let (b, pb) = run(smooth(), 400, &off, &f, 180_000);
        assert!(counts_equal(&pa.counters, &pb.counters));
        let events = pb.counters.gap_events + pb.counters.overlap_events;
        assert!(events >= 2, "{:?}", pb.counters);
        assert_eq!(pb.events().len() as u64, events);
        assert_eq!(pb.counters.smoothing_fade_outs, pb.counters.gap_events);
        assert_eq!(pb.counters.smoothing_crossfades, pb.counters.overlap_events);
        let natural = max_step(&(0..48_000u64).flat_map(f).collect::<Vec<_>>());
        assert!(
            max_step(&b) <= natural + 100,
            "smoothed step {} vs natural {natural}",
            max_step(&b)
        );
        assert!(
            max_step(&a) > natural + 100,
            "control: the plain track has cuts"
        );
    }

    #[test]
    fn silence_is_never_smoothed_and_audio_after_placed_silence_fades_in() {
        // a silent packet (flagged by the source) before an overlap: nothing to fade out, the data after it fades in
        let mut pl = smooth();
        let mut out = Vec::new();
        pl.place(
            stream_pkt(0, 480, &|s| tone(s, 500.0, 9000.0, 1)),
            Some(ns(0)),
        );
        pl.place(
            AudioPacket {
                frames: 4800,
                silent: true,
                device_position: 480,
                ..AudioPacket::default()
            },
            Some(ns(480)),
        );
        pl.place(
            stream_pkt(5280, 4800, &|s| tone(s, 500.0, 9000.0, 1)),
            Some(ns(5280 - 200)),
        );
        for seg in pl.finish(10_000) {
            push_seg(&mut out, seg);
        }
        assert_eq!(pl.counters.overlap_events, 1);
        assert_eq!(
            (
                pl.counters.smoothing_crossfades,
                pl.counters.smoothing_fade_outs,
                pl.counters.smoothing_fade_ins
            ),
            (0, 0, 1)
        );
        // the flagged silence stays exact zeros; the first placed frame after it is quiet (fade-in), not a cut
        assert!(out[480 * 2..5280 * 2].iter().all(|s| *s == 0));
        assert!(out[5280 * 2].unsigned_abs() < 200, "{}", out[5280 * 2]);
        assert!(pl.counters.accounted());
        // a track of silent packets with a gap: nothing to smooth at all
        let mut q = smooth();
        q.place(
            AudioPacket {
                frames: 480,
                silent: true,
                ..AudioPacket::default()
            },
            Some(ns(0)),
        );
        q.place(
            AudioPacket {
                frames: 480,
                silent: true,
                device_position: 480,
                ..AudioPacket::default()
            },
            Some(ns(2000)),
        );
        assert_eq!((q.counters.gap_events, q.counters.smoothing_frames), (1, 0));
    }

    #[test]
    fn already_written_audio_is_never_changed_and_the_short_ramp_is_counted() {
        let mut pl = smooth();
        pl.place(
            stream_pkt(0, 480, &|s| tone(s, 500.0, 9000.0, 1)),
            Some(ns(0)),
        );
        let written = pl.take_ready(480 - 100); // all but 100 frames are written
        assert_eq!(written.iter().map(Segment::frames).sum::<u64>(), 380);
        pl.place(
            stream_pkt(480, 480, &|s| tone(s, 500.0, 9000.0, 1)),
            Some(ns(480 + 1000)),
        );
        assert_eq!(pl.counters.smoothing_fade_outs, 1);
        assert!(pl.counters.smoothing_short >= 1);
        assert_eq!(
            pl.events()[0].smoothed_frames,
            100 + L,
            "fade-out over the 100 held frames only, fade-in over L"
        );
    }

    #[test]
    fn a_lost_source_fades_out_only_what_was_placed_and_nothing_pending_is_ever_written() {
        let origin = std::sync::OnceLock::new();
        let o = Instant::now() - Duration::from_secs(2);
        let _ = origin.set(o);
        let f = |s: u64| tone(s, 500.0, 9000.0, 1);
        let mut ev: VecDeque<AudioEvent> = (0..50u64)
            .map(|k| {
                let mut p = stream_pkt(k * 480, 480, &f);
                p.at = Some(o + Duration::from_nanos(k * 480 * 1_000_000_000 / 48_000));
                AudioEvent::Packet(p)
            })
            .collect();
        ev.push_back(AudioEvent::Lost("identity changed".into()));
        // packets the source still had pending after the loss: never placed (their samples are loud and recognisable)
        for k in 50..60u64 {
            ev.push_back(AudioEvent::Packet(AudioPacket {
                frames: 480,
                samples: vec![31_000; 960],
                at: Some(o + Duration::from_nanos(k * 480 * 1_000_000_000 / 48_000)),
                device_position: k * 480,
                ..AudioPacket::default()
            }));
        }
        let run_with = |smoothing: u64, events: VecDeque<AudioEvent>| {
            let ctl = TrackControl::default();
            *ctl.target.lock().expect("lock") = Some(48_000);
            let feeds: Vec<Box<dyn AudioFeed>> = vec![Box::new(super::tests_support::Script {
                events,
                stopped: false,
            })];
            let mut files = vec![Vec::<u8>::new()];
            let reps = run_tracks_into(feeds, &mut files, &origin, &ctl, smoothing);
            (files.remove(0), reps.into_iter().next().expect("one track"))
        };
        let (plain_bytes, plain_rep) = run_with(0, ev.iter().map(clone_event).collect());
        let (bytes, rep) = run_with(L, ev);
        let s: Vec<i16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        let p: Vec<i16> = plain_bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        assert_eq!(s.len(), 96_000);
        assert!(rep.counters.accounted() && plain_rep.counters.accounted());
        assert_eq!(
            rep.counters.placed_frames, 24_000,
            "nothing after the loss is placed"
        );
        assert!(
            s.iter().all(|v| *v != 31_000),
            "a pending sample of the lost source was written"
        );
        assert!(
            s[24_000 * 2..].iter().all(|v| *v == 0),
            "after the loss the track is silence"
        );
        let diff = differing_frames(&p, &s);
        assert!(
            diff.iter().all(|i| (24_000 - L..24_000).contains(i)),
            "only the placed frames before the loss fade out"
        );
        assert!(
            s[(24_000 - 1) * 2].unsigned_abs() < 200,
            "the end before the loss is quiet: {}",
            s[(24_000 - 1) * 2]
        );
        assert_eq!(rep.counters.smoothing_fade_outs, 1);
        assert_eq!(
            rep.placement_events.last().map(|e| e.kind),
            Some(PlacementEventKind::Loss)
        );
        assert_eq!(plain_rep.counters.smoothing_frames, 0);
    }

    #[test]
    fn the_natural_end_of_a_source_and_the_end_of_the_video_are_not_smoothed() {
        let origin = std::sync::OnceLock::new();
        let o = Instant::now() - Duration::from_secs(2);
        let _ = origin.set(o);
        let f = |s: u64| tone(s, 500.0, 9000.0, 1);
        let mk = || -> VecDeque<AudioEvent> {
            let mut v: VecDeque<AudioEvent> = (0..50u64)
                .map(|k| {
                    let mut p = stream_pkt(k * 480, 480, &f);
                    p.at = Some(o + Duration::from_nanos(k * 480 * 1_000_000_000 / 48_000));
                    AudioEvent::Packet(p)
                })
                .collect();
            v.push_back(AudioEvent::End);
            v
        };
        let go = |smoothing: u64| {
            let ctl = TrackControl::default();
            *ctl.target.lock().expect("lock") = Some(36_000);
            let feeds: Vec<Box<dyn AudioFeed>> = vec![Box::new(super::tests_support::Script {
                events: mk(),
                stopped: false,
            })];
            let mut files = vec![Vec::<u8>::new()];
            let r = run_tracks_into(feeds, &mut files, &origin, &ctl, smoothing);
            (files.remove(0), r)
        };
        let (a, _) = go(0);
        let (b, r) = go(L);
        assert_eq!(
            a, b,
            "a natural end is the source's own signal: written exactly"
        );
        assert_eq!(r[0].counters.smoothing_frames, 0);
    }

    #[test]
    fn the_event_log_is_bounded_and_counts_what_it_drops() {
        let mut pl = smooth();
        let f = |s| tone(s, 500.0, 9000.0, 1);
        // a gap after every packet: more events than the log holds
        for k in 0..(MAX_PLACEMENT_EVENTS as u64 + 10) {
            pl.place(
                stream_pkt(k * 480, 480, &f),
                Some(ns((k * (480 + 200)) as i64)),
            );
            let lim = pl.end().saturating_sub(24_000);
            let _ = pl.take_ready(lim);
        }
        assert_eq!(pl.events().len(), MAX_PLACEMENT_EVENTS);
        assert_eq!(pl.counters.gap_events, MAX_PLACEMENT_EVENTS as u64 + 9);
        assert_eq!(pl.counters.placement_events_dropped, 9);
    }

    #[test]
    fn the_ramp_length_is_bounded() {
        let pl = Placer::new(RATE, DEFAULT_TOLERANCE_FRAMES).with_smoothing(1_000_000);
        assert_eq!(pl.smoothing, MAX_SMOOTHING_FRAMES);
    }

    /// A feed that sets the recording's origin when the loss is read (the loss arrives while the earlier packets still wait for the origin).
    struct OriginAtLoss {
        events: VecDeque<AudioEvent>,
        origin: &'static std::sync::OnceLock<Instant>,
        o: Instant,
    }

    impl AudioFeed for OriginAtLoss {
        fn label(&self) -> String {
            "o".into()
        }
        fn begin(&mut self) -> Result<(), RecError> {
            Ok(())
        }
        fn next(&mut self, _t: Duration) -> AudioEvent {
            let e = self.events.pop_front().unwrap_or(AudioEvent::End);
            if matches!(e, AudioEvent::Lost(_)) {
                let _ = self.origin.set(self.o);
            }
            e
        }
        fn stop(&mut self) {}
        fn stats(&self) -> AudioFeedStats {
            AudioFeedStats::default()
        }
    }

    fn tone_packets(o: Instant, count: u64) -> VecDeque<AudioEvent> {
        (0..count)
            .map(|k| {
                let mut p = stream_pkt(k * 480, 480, &|s| tone(s, 500.0, 9000.0, 1));
                p.at = Some(o + Duration::from_nanos(k * 480 * 1_000_000_000 / 48_000));
                AudioEvent::Packet(p)
            })
            .collect()
    }

    #[test]
    fn a_loss_before_the_origin_places_the_packets_delivered_before_it_and_then_fades_them_out() {
        let go = |smoothing: u64| {
            let origin: &'static std::sync::OnceLock<Instant> =
                Box::leak(Box::new(std::sync::OnceLock::new()));
            let o = Instant::now() - Duration::from_secs(2);
            let mut events = tone_packets(o, 20);
            events.push_back(AudioEvent::Lost("identity changed".into()));
            let ctl = TrackControl::default();
            *ctl.target.lock().expect("lock") = Some(24_000);
            let feeds: Vec<Box<dyn AudioFeed>> = vec![Box::new(OriginAtLoss { events, origin, o })];
            let mut files = vec![Vec::<u8>::new()];
            let reps = run_tracks_into(feeds, &mut files, origin, &ctl, smoothing);
            let s: Vec<i16> = files[0]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b))
                .collect();
            (s, reps.into_iter().next().expect("one track"))
        };
        let (p, _) = go(0);
        let (s, rep) = go(L);
        assert!(rep.counters.accounted());
        assert_eq!(
            rep.counters.placed_frames, 9_600,
            "the packets delivered before the loss are placed"
        );
        let loss = rep.placement_events.last().expect("the loss is logged");
        assert_eq!(
            (loss.kind, loss.at_frame),
            (PlacementEventKind::Loss, 9_600),
            "the loss is at the end of the placed audio, after the late placement"
        );
        assert_eq!(rep.counters.smoothing_fade_outs, 1);
        assert!(
            differing_frames(&p, &s)
                .iter()
                .all(|i| (9_600 - L..9_600).contains(i))
        );
        assert!(
            s[(9_600 - 1) * 2].unsigned_abs() < 200,
            "the placed audio fades out: {}",
            s[(9_600 - 1) * 2]
        );
        assert!(s[9_600 * 2..].iter().all(|v| *v == 0));
    }

    #[test]
    fn a_loss_read_while_the_track_is_drained_ends_the_source_at_once() {
        let origin = std::sync::OnceLock::new();
        let o = Instant::now() - Duration::from_secs(2);
        let _ = origin.set(o);
        // 101 packets reach the target (48_000 frames) before the loss is read: the loss is read by the final drain, the loud packets after it never
        let mut events = tone_packets(o, 101);
        events.push_back(AudioEvent::Idle);
        events.push_back(AudioEvent::Lost("identity changed".into()));
        for k in 101..111u64 {
            events.push_back(AudioEvent::Packet(AudioPacket {
                frames: 480,
                samples: vec![31_000; 960],
                at: Some(o + Duration::from_nanos(k * 480 * 1_000_000_000 / 48_000)),
                device_position: k * 480,
                ..AudioPacket::default()
            }));
        }
        let ctl = TrackControl::default();
        *ctl.target.lock().expect("lock") = Some(48_000);
        let feeds: Vec<Box<dyn AudioFeed>> = vec![Box::new(super::tests_support::Script {
            events,
            stopped: false,
        })];
        let mut files = vec![Vec::<u8>::new()];
        let rep = run_tracks_into(feeds, &mut files, &origin, &ctl, L).remove(0);
        assert!(rep.counters.accounted());
        assert_eq!(
            rep.counters.delivered_frames,
            101 * 480,
            "nothing after the loss is read: {:?}",
            rep.counters
        );
        assert!(rep.lost_reason.is_some());
        assert_eq!(
            rep.placement_events.last().map(|e| e.kind),
            Some(PlacementEventKind::Loss)
        );
        assert!(
            files[0]
                .as_chunks::<2>()
                .0
                .iter()
                .all(|b| i16::from_le_bytes(*b) != 31_000)
        );
    }

    fn clone_event(e: &AudioEvent) -> AudioEvent {
        match e {
            AudioEvent::Packet(p) => AudioEvent::Packet(p.clone()),
            AudioEvent::Lost(s) => AudioEvent::Lost(s.clone()),
            AudioEvent::Idle => AudioEvent::Idle,
            AudioEvent::End => AudioEvent::End,
        }
    }

    /// `run_tracks` with byte-vector files that the caller keeps.
    fn run_tracks_into(
        feeds: Vec<Box<dyn AudioFeed>>,
        files: &mut [Vec<u8>],
        origin: &std::sync::OnceLock<Instant>,
        ctl: &TrackControl,
        smoothing: u64,
    ) -> Vec<AudioTrackReport> {
        let writers: Vec<&mut Vec<u8>> = files.iter_mut().collect();
        run_tracks(
            feeds,
            writers,
            origin,
            ctl,
            DEFAULT_TOLERANCE_FRAMES,
            false,
            smoothing,
        )
    }
}

/// Test feeds shared by the test modules of this file.
#[cfg(test)]
mod tests_support {
    use super::*;

    pub(super) struct Script {
        pub(super) events: VecDeque<AudioEvent>,
        pub(super) stopped: bool,
    }

    impl AudioFeed for Script {
        fn label(&self) -> String {
            "s".into()
        }
        fn begin(&mut self) -> Result<(), RecError> {
            Ok(())
        }
        fn next(&mut self, _t: Duration) -> AudioEvent {
            self.events.pop_front().unwrap_or(if self.stopped {
                AudioEvent::End
            } else {
                AudioEvent::Idle
            })
        }
        fn stop(&mut self) {
            self.stopped = true;
        }
        fn stats(&self) -> AudioFeedStats {
            AudioFeedStats::default()
        }
    }
}
