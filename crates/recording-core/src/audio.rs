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
}

impl TrackCounters {
    /// Both identities of the module documentation hold.
    #[must_use]
    pub fn accounted(&self) -> bool {
        self.delivered_frames
            == self.placed_frames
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
        let n = u64::from(p.frames);
        if n == 0 {
            return;
        }
        let at_ns = if p.timestamp_error { None } else { at_ns };
        let mut skip = 0u64;
        match at_ns {
            None => self.counters.untimed_packets += 1,
            Some(t) => {
                self.drift.add(p.device_position, t);
                // round(t * rate / 1e9), exact in integers
                let num = t * i128::from(self.rate);
                let e = if num >= 0 {
                    (num + 500_000_000) / 1_000_000_000
                } else {
                    (num - 500_000_000) / 1_000_000_000
                };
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
                    if kind == SegKind::Gap {
                        self.counters.gap_events += 1;
                    }
                    self.push(kind, Segment::Silence(e - end));
                } else if e + self.tolerance < end {
                    let drop = (end - e).min(n - skip);
                    skip += drop;
                    self.counters.overlap_dropped_frames += drop;
                    self.counters.overlap_events += 1;
                } else {
                    self.counters.max_absorbed_error_frames =
                        self.counters.max_absorbed_error_frames.max(e.abs_diff(end));
                }
            }
        }
        let rest = n - skip;
        if rest == 0 {
            return;
        }
        if p.silent || p.samples.len() < (n * u64::from(CHANNELS)) as usize {
            // a silent packet's data is never read; a packet without enough samples (never produced by the capture) is placed as silence too
            self.push(SegKind::Data, Segment::Silence(rest));
            if let Some((SegKind::Data, Segment::Silence(_))) = self.held.back() {
                // keep silence-as-data distinct from gaps for the counters (already counted as placed)
            }
        } else {
            let from = (skip * u64::from(CHANNELS)) as usize;
            let to = (n * u64::from(CHANNELS)) as usize;
            let mut v = p.samples;
            v.truncate(to);
            v.drain(..from);
            self.push(SegKind::Data, Segment::Data(v));
        }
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
) -> Vec<AudioTrackReport> {
    use std::sync::atomic::Ordering;
    let n = feeds.len();
    let mut placers: Vec<Placer> = (0..n)
        .map(|_| Placer::new(RATE, tolerance_frames))
        .collect();
    let mut pre: Vec<VecDeque<AudioPacket>> = (0..n).map(|_| VecDeque::new()).collect();
    let mut pre_frames = vec![0u64; n];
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
                                } else if let Some(o) = origin.get() {
                                    place(&mut placers[i], &mut reports[i], p, *o);
                                } else {
                                    placers[i].count_warmup(&p);
                                }
                            }
                            AudioEvent::Lost(why) => {
                                reports[i].lost_reason.get_or_insert(why);
                            }
                            AudioEvent::Idle | AudioEvent::End => break,
                        }
                    }
                    while let Some(q) = pre[i].pop_front() {
                        placers[i].count_warmup(&q);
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
        let reps = run_tracks(feeds, vec![Full], &origin, &ctl, DEFAULT_TOLERANCE_FRAMES);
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
}
