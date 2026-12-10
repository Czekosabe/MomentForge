//! TEST FIXTURE (Task 030, Phase 06-D): a deterministic, fully simulated audio source with its OWN clock - the only "independent clock" this phase may
//! use (a physical one, e.g. a microphone, is not authorised). It is never presented as evidence of a real device's clock: every report that uses it
//! says "simulated".
//!
//! The source runs at `RATE * (1 + ppm / 1e6)` frames per second of true time (QPC / [`Instant`]), so its frame `k` is recorded at true time
//! `start + k / (RATE * (1 + ppm / 1e6))`; it believes it runs at the nominal rate, so its tone is generated per SOURCE frame (`sin(2 pi hz k / RATE)`).
//! Each packet carries the true time of its first frame plus a deterministic jitter (xorshift, uniform +-`jitter_us`), as a capture time stamp would. The
//! 6 kHz markers (`click`) start at every whole second of TRUE time (QPC when an anchor is given) except the seconds divisible by 5 - the scheme of the
//! test generator, so the existing file analysis can align them with the picture.
//!
//! Faults (`fault=kind@ms[:arg]`, several allowed; ms from the start of the source):
//! * `lost@T:reason` - the source is lost (`reason`: `device-loss`, `format-change`, `capture-failure`, `activation`) - the packets read before T are
//!   delivered, then [`AudioEvent::Lost`] with `simulated ...`, then `End`;
//! * `disc@T:ms` - `ms` of source frames are never delivered; the next packet carries the discontinuity flag;
//! * `badts@T` - one packet with a time stamp 10 s in the future (an invalid time stamp);
//! * `untimed@T:n` - the next `n` packets carry no time stamp;
//! * `tserr@T:n` - the next `n` packets carry the time stamp error flag;
//! * `stall@T:ms` - nothing is delivered for `ms`, then the backlog at once (late packets);
//!   (a stall longer than the queue holds - 512 packets, 5.12 s - is an overload: the oldest packets are dropped, counted);
//! * `hang@0` - the source starts but never delivers anything.
//!
//! [`SimSource`] is the pure generator (virtual time, used by the unit tests over long timelines); [`SimFeed`] runs it in real time behind the
//! [`AudioFeed`] seam (bounded queue of 512 packets, oldest dropped and counted).

use crate::RecError;
use crate::audio::{AudioEvent, AudioFeed, AudioFeedStats, AudioPacket, CHANNELS, RATE};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// One fault of the simulated source.
#[derive(Debug, Clone, PartialEq)]
pub enum SimFault {
    Lost(String),
    Discontinuity(u64),
    BadTimestamp,
    Untimed(u32),
    TimestampError(u32),
    Stall(u64),
    Hang,
}

/// The description of a simulated source.
#[derive(Debug, Clone, PartialEq)]
pub struct SimSpec {
    pub label: String,
    /// Clock rate of the source against true time, ppm (positive: more frames per true second).
    pub ppm: f64,
    /// A drift that changes: `ppm + vary_ppm * sin(2 pi t / vary_period_s)`.
    pub vary_ppm: f64,
    pub vary_period_s: f64,
    /// Uniform time stamp jitter, +- microseconds.
    pub jitter_us: u32,
    /// The source starts this long after `begin` (a late source).
    pub offset_ms: u64,
    pub hz: f64,
    pub amp_db: f64,
    pub click: bool,
    pub packet_frames: u32,
    pub faults: Vec<(u64, SimFault)>,
    pub seed: u64,
}

impl Default for SimSpec {
    fn default() -> SimSpec {
        SimSpec {
            label: "S".into(),
            ppm: 0.0,
            vary_ppm: 0.0,
            vary_period_s: 60.0,
            jitter_us: 0,
            offset_ms: 0,
            hz: 1370.0,
            amp_db: -30.0,
            click: false,
            packet_frames: 480,
            faults: Vec::new(),
            seed: 0x9e37_79b9_7f4a_7c15,
        }
    }
}

impl SimSpec {
    /// Parses `label=S,ppm=250,vary=100,period=60,jitter_us=200,offset_ms=0,hz=1370,amp_db=-30,click=1,packet=480,seed=7,fault=disc@4000:50,...`.
    pub fn parse(text: &str) -> Result<SimSpec, String> {
        let mut s = SimSpec::default();
        for kv in text.split(',').filter(|x| !x.is_empty()) {
            let (k, v) = kv
                .split_once('=')
                .ok_or_else(|| format!("sim source: {kv:?} is not key=value"))?;
            let f = |v: &str| {
                v.parse::<f64>()
                    .map_err(|_| format!("sim source: {k}: invalid number {v:?}"))
            };
            let u = |v: &str| {
                v.parse::<u64>()
                    .map_err(|_| format!("sim source: {k}: invalid number {v:?}"))
            };
            match k {
                "label" => s.label = v.into(),
                "ppm" => s.ppm = f(v)?,
                "vary" => s.vary_ppm = f(v)?,
                "period" => s.vary_period_s = f(v)?.max(1.0),
                "jitter_us" => s.jitter_us = u32::try_from(u(v)?).map_err(|e| e.to_string())?,
                "offset_ms" => s.offset_ms = u(v)?.min(60_000),
                "hz" => s.hz = f(v)?,
                "amp_db" => s.amp_db = f(v)?.clamp(-60.0, -24.0),
                "click" => s.click = v == "1",
                "packet" => {
                    s.packet_frames = u32::try_from(u(v)?.clamp(16, 4800)).unwrap_or(480);
                }
                "seed" => s.seed = u(v)?.max(1),
                "fault" => s.faults.push(parse_fault(v)?),
                other => return Err(format!("sim source: unknown key {other:?}")),
            }
        }
        if s.ppm.abs() > 5000.0 || s.vary_ppm.abs() > 5000.0 {
            return Err("sim source: |ppm| at most 5000".into());
        }
        s.faults.sort_by_key(|f| f.0);
        Ok(s)
    }
}

fn parse_fault(v: &str) -> Result<(u64, SimFault), String> {
    let (kind, rest) = v
        .split_once('@')
        .ok_or_else(|| format!("sim fault {v:?}: kind@ms[:arg]"))?;
    let (ms, arg) = rest.split_once(':').unwrap_or((rest, ""));
    let ms: u64 = ms
        .parse()
        .map_err(|_| format!("sim fault {v:?}: invalid time"))?;
    let n = |d: u64| arg.parse::<u64>().unwrap_or(d);
    let f = match kind {
        "lost" => SimFault::Lost(if arg.is_empty() { "device-loss" } else { arg }.into()),
        "disc" => SimFault::Discontinuity(n(50)),
        "badts" => SimFault::BadTimestamp,
        "untimed" => SimFault::Untimed(u32::try_from(n(1)).unwrap_or(1)),
        "tserr" => SimFault::TimestampError(u32::try_from(n(1)).unwrap_or(1)),
        "stall" => SimFault::Stall(n(300).min(60_000)),
        "hang" => SimFault::Hang,
        other => return Err(format!("sim fault: unknown kind {other:?}")),
    };
    Ok((ms, f))
}

/// The text of a simulated loss (always says "simulated").
#[must_use]
pub fn lost_text(reason: &str) -> String {
    match reason {
        "device-loss" => "simulated device loss (AUDCLNT_E_DEVICE_INVALIDATED)".into(),
        "format-change" => "simulated change of the stream format (AUDCLNT_E_UNSUPPORTED_FORMAT after a device change)".into(),
        "capture-failure" => "simulated failure of the capture interface (IAudioCaptureClient::GetBuffer failed)".into(),
        "activation" => "simulated failure of the activation (the source was lost before its first packet)".into(),
        other => format!("simulated loss: {other}"),
    }
}

/// The pure generator: packets of a source with its own clock, in virtual time (nanoseconds of true time from the start of the source).
#[derive(Debug, Clone)]
pub struct SimSource {
    pub spec: SimSpec,
    /// Source frames produced so far (the position of the next frame), including frames skipped by a discontinuity.
    pub position: u64,
    /// True time of the next frame (ns, from the start of the source).
    t_ns: f64,
    rng: u64,
    amp: f64,
    /// True time (ns) of the source start on the marker clock (QPC), for the markers.
    pub marker_origin_ns: i128,
    pending_disc: bool,
    untimed_left: u32,
    tserr_left: u32,
    /// One period of the tone when it divides the rate exactly (cheap and exact over any length).
    table: Vec<f64>,
}

impl SimSource {
    #[must_use]
    pub fn new(spec: SimSpec, marker_origin_ns: i128) -> SimSource {
        let amp = 10f64.powf(spec.amp_db / 20.0) * 32767.0;
        let period = f64::from(RATE) / spec.hz;
        let table = if (period - period.round()).abs() < 1e-9 && (2.0..=4800.0).contains(&period) {
            let n = period.round() as usize;
            (0..n)
                .map(|i| amp * (2.0 * std::f64::consts::PI * i as f64 / n as f64).sin())
                .collect()
        } else {
            Vec::new()
        };
        SimSource {
            table,
            rng: spec.seed.max(1),
            spec,
            position: 0,
            t_ns: 0.0,
            amp,
            marker_origin_ns,
            pending_disc: false,
            untimed_left: 0,
            tserr_left: 0,
        }
    }

    fn jitter_ns(&mut self) -> f64 {
        if self.spec.jitter_us == 0 {
            return 0.0;
        }
        // xorshift64
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        let u = (x >> 11) as f64 / (1u64 << 53) as f64; // [0, 1)
        (u * 2.0 - 1.0) * f64::from(self.spec.jitter_us) * 1000.0
    }

    /// Source frames per true second at true time `t_ns`.
    #[must_use]
    pub fn rate_at(&self, t_ns: f64) -> f64 {
        let ppm = self.spec.ppm
            + self.spec.vary_ppm
                * (2.0 * std::f64::consts::PI * t_ns / 1e9 / self.spec.vary_period_s).sin();
        f64::from(RATE) * (1.0 + ppm * 1e-6)
    }

    /// True time (ns from the start) of the next frame.
    #[must_use]
    pub fn next_time_ns(&self) -> f64 {
        self.t_ns
    }

    /// True time (ns) at which the next packet is complete.
    #[must_use]
    pub fn next_complete_ns(&self) -> f64 {
        self.t_ns + f64::from(self.spec.packet_frames) * 1e9 / self.rate_at(self.t_ns)
    }

    /// Skips `ms` of source frames (a discontinuity: they are never delivered).
    pub fn skip_ms(&mut self, ms: u64) {
        let frames = (self.rate_at(self.t_ns) * ms as f64 / 1000.0).round() as u64;
        self.t_ns += frames as f64 * 1e9 / self.rate_at(self.t_ns);
        self.position += frames;
        self.pending_disc = true;
    }

    pub fn set_untimed(&mut self, n: u32) {
        self.untimed_left = n;
    }

    pub fn set_timestamp_error(&mut self, n: u32) {
        self.tserr_left = n;
    }

    /// The next packet and the true time (ns from the start) its time stamp claims (`None`: untimed).
    pub fn packet(&mut self) -> (AudioPacket, Option<f64>) {
        let n = self.spec.packet_frames;
        let start_ns = self.t_ns;
        let rate = self.rate_at(start_ns);
        let mut samples = Vec::with_capacity(n as usize * CHANNELS as usize);
        let w = 2.0 * std::f64::consts::PI * self.spec.hz / f64::from(RATE);
        for i in 0..u64::from(n) {
            let k = self.position + i;
            // the tone in source time (the source believes it runs at RATE); the phase is reduced exactly so long runs keep full precision
            let mut v = if self.table.is_empty() {
                // the phase is reduced over 1000 periods so long runs keep their precision
                let period = f64::from(RATE) / self.spec.hz;
                self.amp * (w * ((k as f64) % (period * 1000.0))).sin()
            } else {
                self.table[(k % self.table.len() as u64) as usize]
            };
            if self.spec.click {
                // the marker: true time of this frame on the marker clock
                let t = self.marker_origin_ns + (start_ns + i as f64 * 1e9 / rate) as i128;
                let (sec, within) = (t.div_euclid(1_000_000_000), t.rem_euclid(1_000_000_000));
                if within < 30_000_000 && sec % 5 != 0 {
                    let tw = within as f64 / 1e9;
                    v += 10f64.powf(-30.0 / 20.0)
                        * 32767.0
                        * (2.0 * std::f64::consts::PI * 6000.0 * tw).sin();
                }
            }
            let s = v.round().clamp(-32768.0, 32767.0) as i16;
            samples.push(s);
            samples.push(s);
        }
        let at = if self.untimed_left > 0 {
            self.untimed_left -= 1;
            None
        } else {
            Some(start_ns + self.jitter_ns())
        };
        let tserr = self.tserr_left > 0;
        if tserr {
            self.tserr_left -= 1;
        }
        let p = AudioPacket {
            frames: n,
            samples,
            silent: false,
            at: None,
            device_position: self.position,
            discontinuity: std::mem::take(&mut self.pending_disc),
            timestamp_error: tserr,
        };
        self.position += u64::from(n);
        self.t_ns += f64::from(n) * 1e9 / rate;
        (p, at)
    }
}

/// The simulated source in real time behind the [`AudioFeed`] seam.
#[derive(Debug)]
pub struct SimFeed {
    src: SimSource,
    /// (Instant, marker-clock ns) read at the same moment: maps true time to the marker clock (QPC). `None`: markers on the Instant scale of `begin`.
    anchor: Option<(Instant, i128)>,
    start: Option<Instant>,
    q: VecDeque<AudioEvent>,
    capacity: usize,
    stats: AudioFeedStats,
    faults: VecDeque<(u64, SimFault)>,
    stall_until_ns: f64,
    lost: Option<String>,
    hang: bool,
    stopped: bool,
    ended: bool,
}

impl SimFeed {
    #[must_use]
    pub fn new(spec: SimSpec, anchor: Option<(Instant, i128)>) -> SimFeed {
        let faults = spec.faults.iter().cloned().collect();
        SimFeed {
            src: SimSource::new(spec, 0),
            anchor,
            start: None,
            q: VecDeque::new(),
            capacity: 512,
            stats: AudioFeedStats {
                format: "simulated 48000 Hz 2 ch s16 (independent simulated clock)".into(),
                ..AudioFeedStats::default()
            },
            faults,
            stall_until_ns: 0.0,
            lost: None,
            hang: false,
            stopped: false,
            ended: false,
        }
    }

    fn enqueue(&mut self, e: AudioEvent) {
        // full: the OLDEST PACKET is dropped and counted (an event that is not a packet is never dropped; today only a loss is, and it is queued
        // after production has stopped)
        if self.q.len() >= self.capacity
            && let Some(i) = self
                .q
                .iter()
                .position(|x| matches!(x, AudioEvent::Packet(_)))
            && let Some(AudioEvent::Packet(old)) = self.q.remove(i)
        {
            self.stats.overflow_packets += 1;
            self.stats.overflow_frames += u64::from(old.frames);
        }
        self.q.push_back(e);
        self.stats.max_queued = self.stats.max_queued.max(self.q.len() as u64);
    }

    fn produce(&mut self, start: Instant) {
        if self.lost.is_some() || self.hang || self.stopped {
            return;
        }
        let now_ns = Instant::now().saturating_duration_since(start).as_nanos() as f64;
        // bounded work per call: at most 2 s of packets
        for _ in 0..200 {
            // faults due before the next packet (on the source's own time line: deterministic)
            while let Some((ms, _)) = self.faults.front()
                && (*ms as f64) * 1e6 <= self.src.next_time_ns()
            {
                let Some((_, f)) = self.faults.pop_front() else {
                    break;
                };
                match f {
                    SimFault::Lost(r) => {
                        let why = lost_text(&r);
                        self.lost = Some(why.clone());
                        self.stats.lost_reason = Some(why.clone());
                        self.q.push_back(AudioEvent::Lost(why));
                        return;
                    }
                    SimFault::Discontinuity(ms) => self.src.skip_ms(ms),
                    SimFault::BadTimestamp => {
                        let (mut p, at) = self.src.packet();
                        let at = at.map(|a| a + 10e9);
                        p.at = at.map(|a| start + Duration::from_nanos(a.max(0.0) as u64));
                        self.count(&p);
                        self.enqueue(AudioEvent::Packet(p));
                    }
                    SimFault::Untimed(n) => self.src.set_untimed(n),
                    SimFault::TimestampError(n) => self.src.set_timestamp_error(n),
                    SimFault::Stall(ms) => self.stall_until_ns = now_ns + ms as f64 * 1e6,
                    SimFault::Hang => {
                        self.hang = true;
                        return;
                    }
                }
            }
            if now_ns < self.stall_until_ns || self.src.next_complete_ns() > now_ns {
                return;
            }
            let (mut p, at) = self.src.packet();
            p.at = at.map(|a| start + Duration::from_nanos(a.max(0.0) as u64));
            self.count(&p);
            self.enqueue(AudioEvent::Packet(p));
        }
    }

    fn count(&mut self, p: &AudioPacket) {
        self.stats.packets += 1;
        self.stats.frames += u64::from(p.frames);
        self.stats.max_packet_frames = self.stats.max_packet_frames.max(u64::from(p.frames));
        if p.at.is_none() {
            self.stats.untimed_packets += 1;
        }
    }
}

impl AudioFeed for SimFeed {
    fn label(&self) -> String {
        format!("{} (simulated)", self.src.spec.label)
    }

    fn begin(&mut self) -> Result<(), RecError> {
        let start = Instant::now() + Duration::from_millis(self.src.spec.offset_ms);
        // the markers of the source run on the marker clock (QPC) when an anchor is given
        let origin = match self.anchor {
            Some((i, q)) => {
                q + i128::try_from(start.saturating_duration_since(i).as_nanos()).unwrap_or(0)
                    - i128::try_from(i.saturating_duration_since(start).as_nanos()).unwrap_or(0)
            }
            None => 0,
        };
        self.src.marker_origin_ns = origin;
        self.start = Some(start);
        Ok(())
    }

    fn next(&mut self, timeout: Duration) -> AudioEvent {
        let Some(start) = self.start else {
            return AudioEvent::End;
        };
        if Instant::now() >= start {
            self.produce(start);
        }
        if let Some(e) = self.q.pop_front() {
            return e;
        }
        if self.ended {
            return AudioEvent::End;
        }
        if self.stopped || self.lost.is_some() {
            self.ended = true;
            return AudioEvent::End;
        }
        if !timeout.is_zero() {
            std::thread::sleep(timeout.min(Duration::from_millis(5)));
        }
        AudioEvent::Idle
    }

    fn stop(&mut self) {
        self.stopped = true;
    }

    fn stats(&self) -> AudioFeedStats {
        self.stats.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_specification_parses_and_refuses_what_it_does_not_know() {
        let s = SimSpec::parse(
            "label=S,ppm=-250,jitter_us=200,offset_ms=3000,click=1,fault=disc@4000:50,fault=lost@2000:format-change",
        )
        .expect("parse");
        assert_eq!(s.ppm, -250.0);
        assert_eq!(s.offset_ms, 3000);
        assert!(s.click);
        assert_eq!(
            s.faults,
            vec![
                (2000, SimFault::Lost("format-change".into())),
                (4000, SimFault::Discontinuity(50))
            ]
        );
        assert!(SimSpec::parse("ppm=x").is_err());
        assert!(SimSpec::parse("colour=red").is_err());
        assert!(SimSpec::parse("ppm=99999").is_err());
        assert!(SimSpec::parse("fault=explode@1").is_err());
        assert!(lost_text("device-loss").starts_with("simulated"));
    }

    #[test]
    fn the_source_runs_on_its_own_clock() {
        for ppm in [-250.0, 0.0, 250.0] {
            let mut s = SimSource::new(
                SimSpec {
                    ppm,
                    ..SimSpec::default()
                },
                0,
            );
            // 100 s of true time: frames = 100 * RATE * (1 + ppm)
            while s.next_time_ns() < 100e9 {
                let _ = s.packet();
            }
            let expected = 100.0 * f64::from(RATE) * (1.0 + ppm * 1e-6);
            assert!(
                (s.position as f64 - expected).abs() <= 480.0,
                "{ppm}: {} vs {expected}",
                s.position
            );
        }
    }
}
