//! Encoding stage of the capture worker (Task 006, P01-D): scheduler output -> BGRA->NV12 on the GPU -> hardware MFT ->
//! packets -> bounded test sink. EXPERIMENTAL; the architecture and its limits are in docs/adr/0009-hardware-encoder-integration.md.
//!
//! Rules enforced here:
//! * NO silent software fallback: if the hardware encoder cannot start, [`EncodePipeline::new`] fails and the session does not start;
//! * NO read-back of frames: the frame stays on the GPU from the scheduler lease to the encoder (one GPU->GPU conversion);
//! * a ring of [`RING`] NV12 textures; a slot is reused only when fewer than `RING - 1` frames are in flight, i.e. when the packet
//!   of the frame that used it has already come back (no B-frames, no look-ahead: output order = input order). When the ring
//!   is full the NEW frame is dropped and counted (`overload_drops`) — the capture loop never blocks on the encoder;
//! * packets are written to a size-limited file (`max_bytes`): when the limit is reached encoding stops (`stopped_by_size_limit`)
//!   and the session continues without it; the sidecar CSV holds the exact PTS of every packet;
//! * the encoder is drained (all submitted frames yield packets) before the session reports its end.

use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use mf_harness::json::Json;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D};

use crate::mfenc::{Codec, EncoderConfig, MfEncoder, Packet, RateControl, SizeGate};
use crate::nv12::{COLOR_DESCRIPTION, Nv12Converter};
use crate::stream_stats::Hist;

/// NV12 ring size (maximum frames in flight is `RING - 1`).
pub const RING: usize = 8;

/// Requested encoding of a session.
#[derive(Debug, Clone)]
pub struct EncodeSpec {
    /// Codec.
    pub codec: Codec,
    /// Rate control.
    pub rc: RateControl,
    /// GOP length in frames.
    pub gop: u32,
    /// Output directory (stream, sidecar).
    pub dir: PathBuf,
    /// File label.
    pub label: String,
    /// Frame rate (num, den) of the output timeline.
    pub fps: (u32, u32),
    /// Maximum bytes written to the stream file.
    pub max_bytes: u64,
    /// PCI vendor id of the adapter that owns the textures.
    pub vendor_id: u32,
    /// Adapter LUID.
    pub luid: Option<(i32, u32)>,
    /// Longest wait for `NeedInput` per frame in milliseconds (default 2).
    pub submit_wait_ms: u64,
    /// `CODECAPI_AVLowLatencyMode`: `None` = vendor default (AMD off, others on — see [`default_low_latency`]), `Some` = explicit override.
    pub low_latency: Option<bool>,
    /// TEST ONLY: vendor id used instead of the adapter vendor (proves that a missing hardware encoder is an explicit error).
    pub test_vendor_override: Option<u32>,
    /// TEST ONLY: every 5 s the encoder is not serviced for this many milliseconds (simulated encoder overload).
    pub test_stall_ms: u64,
}

/// The encoding stage.
pub struct EncodePipeline {
    // drop order: the encoder (MFT) goes first, then the textures and the converter it may still reference
    enc: MfEncoder,
    spec: EncodeSpec,
    device: ID3D11Device,
    conv: Nv12Converter,
    ring: Vec<ID3D11Texture2D>,
    next: usize,
    size: (u32, u32),
    stream: std::io::BufWriter<std::fs::File>,
    sidecar: std::io::BufWriter<std::fs::File>,
    stream_path: PathBuf,
    meta: Vec<(i64, u32)>,
    pending_times: VecDeque<(i64, Instant)>,
    gate: SizeGate,
    low_latency_resolved: bool,
    index: u64,
    /// Hard limit reached: no more frames are accepted.
    stopped_by_limit: bool,
    /// Frames offered by the scheduler.
    pub offered: u64,
    /// Frames dropped because the ring was full (overload policy).
    pub overload_drops: u64,
    /// Frames dropped because their size differs from the encoder size (resize is not supported in this PoC).
    pub size_mismatch_drops: u64,
    /// Frames the encoder refused (no NeedInput within the short wait).
    pub refused: u64,
    /// Frames dropped after the size limit stopped the encoding.
    pub dropped_after_limit: u64,
    convert_cpu_ms: Hist,
    submit_cpu_ms: Hist,
    latency_ms: Hist,
    need_input_wait_ms: Hist,
    on_frame_ms: Hist,
    poll_ms: Hist,
    write_ms: Hist,
    init_ms: f64,
    drained_ok: Option<bool>,
    last_error: Option<String>,
    stall_started: Instant,
}

impl std::fmt::Debug for EncodePipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EncodePipeline")
            .field("label", &self.spec.label)
            .field("offered", &self.offered)
            .finish_non_exhaustive()
    }
}

impl EncodePipeline {
    /// Starts the hardware encoder for frames of `size`; fails (no fallback) when no hardware encoder can be started.
    pub fn new(
        spec: EncodeSpec,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        size: (u32, u32),
    ) -> Result<Self, String> {
        std::fs::create_dir_all(&spec.dir).map_err(|e| format!("encoder output dir: {e}"))?;
        let t0 = Instant::now();
        let conv = Nv12Converter::new(device, ctx, size.0, size.1, spec.fps)?;
        let ring = (0..RING)
            .map(|_| conv.create_nv12_texture())
            .collect::<Result<Vec<_>, _>>()?;
        let spec_limit = spec.max_bytes;
        let low_latency_resolved = spec
            .low_latency
            .unwrap_or_else(|| crate::mfenc::default_low_latency(spec.vendor_id));
        let cfg = EncoderConfig {
            codec: spec.codec,
            width: size.0,
            height: size.1,
            fps: spec.fps,
            rc: spec.rc,
            gop: spec.gop,
            b_frames: 0,
            luid: spec.luid,
            vendor_id: Some(spec.test_vendor_override.unwrap_or(spec.vendor_id)),
            low_latency: low_latency_resolved,
        };
        let mut enc = MfEncoder::new(device, &cfg).map_err(|e| {
            format!("hardware encoder initialisation failed (no software fallback): {e}")
        })?;
        // not an error when it takes longer: the first frames are then refused and counted
        let _ = enc.wait_ready(Duration::from_secs(2));
        let ext = if spec.codec == Codec::H264 {
            "h264"
        } else {
            "h265"
        };
        let stream_path = spec.dir.join(format!("{}.{ext}", spec.label));
        let stream = std::io::BufWriter::with_capacity(
            1 << 20,
            std::fs::File::create(&stream_path).map_err(|e| format!("stream file: {e}"))?,
        );
        let mut sidecar = std::io::BufWriter::new(
            std::fs::File::create(spec.dir.join(format!("{}.pts.csv", spec.label)))
                .map_err(|e| format!("sidecar file: {e}"))?,
        );
        let _ = writeln!(sidecar, "index,pts_100ns,dur_100ns,key,bytes");
        Ok(Self {
            spec,
            device: device.clone(),
            conv,
            ring,
            next: 0,
            enc,
            size,
            stream,
            sidecar,
            stream_path,
            meta: Vec::new(),
            pending_times: VecDeque::new(),
            gate: SizeGate::new(spec_limit),
            low_latency_resolved,
            index: 0,
            stopped_by_limit: false,
            offered: 0,
            overload_drops: 0,
            size_mismatch_drops: 0,
            refused: 0,
            dropped_after_limit: 0,
            convert_cpu_ms: Hist::millis(),
            submit_cpu_ms: Hist::millis(),
            latency_ms: Hist::millis(),
            need_input_wait_ms: Hist::millis(),
            on_frame_ms: Hist::millis(),
            poll_ms: Hist::millis(),
            write_ms: Hist::millis(),
            init_ms: t0.elapsed().as_secs_f64() * 1e3,
            drained_ok: None,
            last_error: None,
            stall_started: Instant::now(),
        })
    }

    /// Offers one scheduler frame (`tex` = BGRA lease texture). Never blocks for more than a short bounded wait.
    pub fn on_frame(&mut self, tex: &ID3D11Texture2D, pts_ns: u64, frame_size: (u32, u32)) {
        self.offered += 1;
        let on_frame_t0 = Instant::now();
        self.on_frame_inner(tex, pts_ns, frame_size);
        self.on_frame_ms
            .add(on_frame_t0.elapsed().as_secs_f64() * 1e3);
    }

    fn on_frame_inner(&mut self, tex: &ID3D11Texture2D, pts_ns: u64, frame_size: (u32, u32)) {
        if self.spec.test_stall_ms > 0 && self.stall_started.elapsed() >= Duration::from_secs(5) {
            // simulated overload: the encoder is not serviced for `test_stall_ms`
            if self.stall_started.elapsed()
                < Duration::from_secs(5) + Duration::from_millis(self.spec.test_stall_ms)
            {
                self.refused += 1;
                return;
            }
            self.stall_started = Instant::now();
        }
        if self.stopped_by_limit {
            self.dropped_after_limit += 1;
            return;
        }
        if frame_size != self.size {
            self.size_mismatch_drops += 1;
            return;
        }
        let _ = self.enc.pump();
        self.collect();
        if self.enc.in_flight() >= (RING as u64 - 1) {
            self.overload_drops += 1;
            return;
        }
        let slot = self.ring[self.next % RING].clone();
        let t0 = Instant::now();
        if let Err(e) = self.conv.convert(tex, &slot) {
            self.refused += 1;
            self.last_error.get_or_insert(e);
            return;
        }
        self.convert_cpu_ms.add(t0.elapsed().as_secs_f64() * 1e3);
        let pts = (pts_ns / 100) as i64;
        let dur = (10_000_000u64 * u64::from(self.spec.fps.1) / u64::from(self.spec.fps.0)) as i64;
        let t1 = Instant::now();
        let wait = Duration::from_millis(self.spec.submit_wait_ms);
        let submitted = self.enc.submit(&slot, pts, dur, wait);
        self.need_input_wait_ms
            .add(self.enc.last_submit_wait_us as f64 / 1e3);
        match submitted {
            Ok(true) => {
                self.next += 1;
                self.pending_times.push_back((pts, Instant::now()));
            }
            Ok(false) => self.refused += 1,
            Err(e) => {
                self.refused += 1;
                self.last_error.get_or_insert(e);
            }
        }
        self.submit_cpu_ms.add(t1.elapsed().as_secs_f64() * 1e3);
    }

    /// Call once per loop iteration: collects packets that are ready.
    pub fn poll(&mut self) {
        let t0 = Instant::now();
        let _ = self.enc.pump();
        self.collect();
        self.poll_ms.add(t0.elapsed().as_secs_f64() * 1e3);
    }

    fn collect(&mut self) {
        let pk: Vec<Packet> = self.enc.take_packets();
        for p in pk {
            let found = self
                .pending_times
                .iter()
                .position(|(t, _)| *t == p.pts_100ns);
            if let Some((_, at)) = found.and_then(|i| self.pending_times.remove(i)) {
                self.latency_ms.add(at.elapsed().as_secs_f64() * 1e3);
            }
            if !self.gate.admit(p.data.len()) {
                // HARD limit: the whole packet is refused (never a partial packet), the stream stays decodable up to here
                self.stopped_by_limit = true;
                continue;
            }
            let w0 = Instant::now();
            let _ = self.stream.write_all(&p.data);
            let _ = writeln!(
                self.sidecar,
                "{},{},{},{},{}",
                self.index,
                p.pts_100ns,
                p.dur_100ns,
                u8::from(p.key),
                p.data.len()
            );
            self.meta.push((p.pts_100ns, p.data.len() as u32));
            self.index += 1;
            self.write_ms.add(w0.elapsed().as_secs_f64() * 1e3);
        }
    }

    /// Drains the encoder (every accepted frame yields its packet) and flushes the files.
    pub fn finish(&mut self) {
        let ok = self.enc.drain(Duration::from_secs(10)).is_ok();
        self.drained_ok = Some(ok);
        self.collect();
        let _ = self.stream.flush();
        let _ = self.sidecar.flush();
    }

    /// Report section of the session.
    #[must_use]
    pub fn report(&self) -> Json {
        let st = &self.enc.stats;
        let video_s = st.inputs as f64 * f64::from(self.spec.fps.1) / f64::from(self.spec.fps.0);
        let avg = if video_s > 0.0 {
            self.gate.written() as f64 * 8.0 / video_s
        } else {
            0.0
        };
        let mut best = 0f64;
        let (mut j, mut sum) = (0usize, 0u64);
        for i in 0..self.meta.len() {
            while j < self.meta.len() && self.meta[j].0 < self.meta[i].0 + 10_000_000 {
                sum += u64::from(self.meta[j].1);
                j += 1;
            }
            best = best.max(sum as f64 * 8.0);
            sum -= u64::from(self.meta[i].1);
        }
        Json::obj([
            ("codec", Json::str(self.spec.codec.name())),
            ("mft", Json::str(self.enc.mft_name.clone())),
            (
                "rate_control_request",
                Json::str(format!("{:?}", self.spec.rc)),
            ),
            (
                "rate_control_applied_by_driver",
                Json::Obj(
                    self.enc
                        .applied
                        .iter()
                        .map(|(k, v)| (k.clone(), Json::str(v.clone())))
                        .collect(),
                ),
            ),
            ("gop_requested", Json::UInt(u64::from(self.spec.gop))),
            (
                "frame_size",
                Json::str(format!("{}x{}", self.size.0, self.size.1)),
            ),
            ("color", Json::str(COLOR_DESCRIPTION)),
            ("init_ms", Json::Num(self.init_ms)),
            ("frames_offered_by_scheduler", Json::UInt(self.offered)),
            ("frames_accepted_by_encoder", Json::UInt(st.inputs)),
            ("packets", Json::UInt(st.outputs)),
            ("key_frames", Json::UInt(st.keys)),
            ("stream_bytes_written", Json::UInt(self.gate.written())),
            ("packets_written", Json::UInt(self.index)),
            (
                "packets_discarded_by_size_limit",
                Json::UInt(self.gate.discarded_packets),
            ),
            (
                "bytes_discarded_by_size_limit",
                Json::UInt(self.gate.discarded_bytes),
            ),
            ("stopped_by_size_limit", Json::Bool(self.stopped_by_limit)),
            ("max_bytes_limit", Json::UInt(self.spec.max_bytes)),
            ("average_bitrate_bps", Json::Num(avg)),
            ("max_bitrate_1s_window_bps", Json::Num(best)),
            ("overload_drops_ring_full", Json::UInt(self.overload_drops)),
            ("size_mismatch_drops", Json::UInt(self.size_mismatch_drops)),
            ("refused_by_encoder_or_converter", Json::UInt(self.refused)),
            (
                "dropped_after_size_limit",
                Json::UInt(self.dropped_after_limit),
            ),
            ("max_frames_in_flight", Json::UInt(st.max_in_flight)),
            ("ring_textures", Json::UInt(RING as u64)),
            ("frames_in_flight_at_end", Json::UInt(self.enc.in_flight())),
            (
                "first_error",
                self.last_error.clone().map_or(Json::Null, Json::Str),
            ),
            ("drain_ok", self.drained_ok.map_or(Json::Null, Json::Bool)),
            ("convert_cpu_submit_ms", self.convert_cpu_ms.to_json()),
            (
                "convert_gpu_ms",
                Json::str(
                    "NOT MEASURED: GPU timestamp queries around VideoProcessorBlt returned 0 (video-engine work is not covered by the 3D timestamps); see the engine utilisation counters",
                ),
            ),
            ("submit_to_encoder_cpu_ms", self.submit_cpu_ms.to_json()),
            (
                "stage_ms",
                Json::obj([
                    ("on_frame_total", self.on_frame_ms.to_json()),
                    ("convert_submit_cpu", self.convert_cpu_ms.to_json()),
                    (
                        "submit_call_incl_need_input_wait",
                        self.submit_cpu_ms.to_json(),
                    ),
                    ("need_input_wait", self.need_input_wait_ms.to_json()),
                    ("poll_pump_collect_write", self.poll_ms.to_json()),
                    ("packet_write", self.write_ms.to_json()),
                    ("latency_submit_to_packet", self.latency_ms.to_json()),
                ]),
            ),
            ("submit_wait_ms", Json::UInt(self.spec.submit_wait_ms)),
            ("low_latency", Json::Bool(self.low_latency_resolved)),
            (
                "low_latency_source",
                Json::str(if self.spec.low_latency.is_some() {
                    "explicit override"
                } else {
                    "vendor default"
                }),
            ),
            (
                "encode_latency_ms_submit_to_packet",
                self.latency_ms.to_json(),
            ),
            ("stream_file", Json::str(self.stream_path.to_string_lossy())),
            ("device_is_the_capture_device", Json::Bool(true)),
            (
                "gpu_copies_per_frame",
                Json::str(
                    "scheduler lease copy (WGC texture -> pooled texture) + 1 BGRA->NV12 conversion; no CPU read-back; internal copies of the driver/MFT are not observable (UNVERIFIED)",
                ),
            ),
        ])
    }

    /// The device the encoder shares with the capture (kept so that the textures cannot outlive it).
    #[must_use]
    pub fn device(&self) -> &ID3D11Device {
        &self.device
    }
}
