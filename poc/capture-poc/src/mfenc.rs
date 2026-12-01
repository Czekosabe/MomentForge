//! Hardware video encoder through Media Foundation (async hardware MFT) fed with D3D11 NV12 textures (Task 006, P01-D).
//! EXPERIMENTAL; the chosen integration path of the PoC is documented in docs/adr/0009-hardware-encoder-integration.md.
//!
//! * Only HARDWARE encoder MFTs are enumerated (`MFT_ENUM_FLAG_HARDWARE`), optionally restricted to one adapter
//!   (`MFT_ENUM_ADAPTER_LUID`). There is NO fallback: if no hardware encoder exists for the request, creation fails.
//! * The MFT is asynchronous: `ProcessInput` only after `METransformNeedInput`, `ProcessOutput` only after
//!   `METransformHaveOutput` (docs/RESEARCH.md, Task 006). Input is a texture wrapped with `MFCreateDXGISurfaceBuffer` — no CPU copy.
//! * All queues are bounded: at most one pending input per `NeedInput` event; packets are returned to the caller immediately.
//! * Rate control is set through `ICodecAPI`; the value actually accepted by the driver is read back and reported.

#![allow(unsafe_code)] // Media Foundation COM calls through the `windows` crate; SAFETY comments below (docs/UNSAFE_INVENTORY.md)

use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Variant::{
    VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4, VT_UI4, VT_UI8,
};
use windows::core::{GUID, Interface};

/// Video codec of the encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    /// H.264 / AVC.
    H264,
    /// H.265 / HEVC.
    Hevc,
}

impl Codec {
    /// Parses `h264` / `hevc`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "h264" => Some(Self::H264),
            "hevc" => Some(Self::Hevc),
            _ => None,
        }
    }

    /// Stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
        }
    }

    fn subtype(self) -> GUID {
        match self {
            Self::H264 => MFVideoFormat_H264,
            Self::Hevc => MFVideoFormat_HEVC,
        }
    }
}

/// Rate-control request (research settings, not user settings).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RateControl {
    /// Quality mode with a fixed QP (`CODECAPI_AVEncVideoEncodeQP`).
    Cqp {
        /// Quantiser value.
        qp: u32,
    },
    /// Peak-constrained VBR.
    Vbr {
        /// Mean bitrate in bits/s.
        mean_bps: u32,
        /// Peak bitrate in bits/s.
        max_bps: u32,
    },
    /// Constant bitrate.
    Cbr {
        /// Bitrate in bits/s.
        bps: u32,
    },
}

impl RateControl {
    /// Short name for reports.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Cqp { .. } => "CQP",
            Self::Vbr { .. } => "VBR",
            Self::Cbr { .. } => "CBR",
        }
    }
}

/// Encoder configuration.
#[derive(Debug, Clone)]
pub struct EncoderConfig {
    /// Codec.
    pub codec: Codec,
    /// Frame width.
    pub width: u32,
    /// Frame height.
    pub height: u32,
    /// Frame rate numerator and denominator.
    pub fps: (u32, u32),
    /// Rate control.
    pub rc: RateControl,
    /// GOP length in frames (0 = driver default).
    pub gop: u32,
    /// Number of B-frames (0 = none; the PoC default).
    pub b_frames: u32,
    /// Adapter LUID (`high`, `low`) passed to the enumeration as `MFT_ENUM_ADAPTER_LUID`. MEASURED (Task 006, D01): the
    /// enumeration does NOT filter by it on the tested drivers, so the vendor id below is what selects the encoder.
    pub luid: Option<(i32, u32)>,
    /// PCI vendor id of the adapter that renders/owns the textures (0x10DE NVIDIA, 0x1002 AMD); only an MFT of this vendor is used.
    pub vendor_id: Option<u32>,
    /// `CODECAPI_AVLowLatencyMode` (PoC default: on). Exposed so that the AMD diagnosis can compare it (Task 007).
    pub low_latency: bool,
}

/// Vendor default of `CODECAPI_AVLowLatencyMode` (Task 007, MEASURED in the AMD diagnosis D16): with the mode ON the AMD MFT makes the
/// `ProcessOutput` that follows `METransformHaveOutput` wait for the frame to be encoded (about one frame period, 16.7 ms mean on the
/// tested iGPU), which blocks the capture thread and produced 6.6-10 % skipped slots; with the mode OFF the same call costs ~0.2 ms and
/// skipped slots fall to ~0.2 %, at the price of a larger encode latency (p50 32 ms instead of 16 ms). Other vendors keep the mode ON
/// (NVIDIA: verified with it ON). The command line can override the default (`--enc-low-latency 0|1`).
#[must_use]
pub fn default_low_latency(vendor_id: u32) -> bool {
    vendor_id != 0x1002
}

/// HARD size limit of an elementary-stream file (Task 007): a packet is written **only if the whole packet fits**
/// (`written + len <= limit`). After the first refused packet the gate stays closed for good, so the stream never contains a
/// hole (a later, smaller packet would reference a missing one) and never exceeds the limit. Container overhead is **not**
/// part of this PoC file (raw Annex-B); a muxer must add its own overhead to the budget (REQ-SAV-06).
#[derive(Debug, Clone)]
pub struct SizeGate {
    limit: u64,
    written: u64,
    closed: bool,
    /// Packets refused by the gate (including everything after the first refusal).
    pub discarded_packets: u64,
    /// Bytes of those packets.
    pub discarded_bytes: u64,
}

impl SizeGate {
    /// New gate with `limit` bytes.
    #[must_use]
    pub fn new(limit: u64) -> Self {
        Self {
            limit,
            written: 0,
            closed: false,
            discarded_packets: 0,
            discarded_bytes: 0,
        }
    }

    /// `true` = write the packet (and it is counted); `false` = discard it (the whole packet).
    pub fn admit(&mut self, len: usize) -> bool {
        let len = len as u64;
        if !self.closed
            && self
                .written
                .checked_add(len)
                .is_some_and(|t| t <= self.limit)
        {
            self.written += len;
            return true;
        }
        self.closed = true;
        self.discarded_packets += 1;
        self.discarded_bytes += len;
        false
    }

    /// Bytes admitted so far (never above the limit).
    #[must_use]
    pub fn written(&self) -> u64 {
        self.written
    }

    /// The limit stopped the stream.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed
    }
}

/// One encoded packet.
#[derive(Debug, Clone)]
pub struct Packet {
    /// Presentation time in 100 ns units (as given to `submit`).
    pub pts_100ns: i64,
    /// Duration in 100 ns units.
    pub dur_100ns: i64,
    /// Clean point (key frame).
    pub key: bool,
    /// Encoded bytes (Annex B for H.264/HEVC).
    pub data: Vec<u8>,
}

/// Counters of the encoder wrapper.
#[derive(Debug, Clone, Default)]
pub struct EncStats {
    /// Frames accepted by `ProcessInput`.
    pub inputs: u64,
    /// Submissions refused because the MFT did not ask for input in time (backpressure).
    pub refused: u64,
    /// Packets received.
    pub outputs: u64,
    /// Encoded bytes received.
    pub bytes: u64,
    /// Key frames among the packets.
    pub keys: u64,
    /// Wall time spent inside `ProcessInput` (microseconds, sum).
    pub input_us: u64,
    /// Wall time spent waiting for `NeedInput` in `submit` (microseconds, sum).
    pub wait_us: u64,
    /// Largest number of frames submitted but not yet returned as packets.
    pub max_in_flight: u64,
}

/// A hardware encoder MFT found by the enumeration.
#[derive(Debug, Clone)]
pub struct MftInfo {
    /// Friendly name.
    pub name: String,
    /// Hardware vendor id attribute (text), if present.
    pub vendor: String,
    /// Adapter LUID the enumeration was restricted to (`None` = unrestricted).
    pub luid: Option<(i32, u32)>,
}

impl RateControl {
    /// Parses `cqp:Q`, `vbr:MEAN:MAX` or `cbr:BPS` (bits per second).
    #[must_use]
    pub fn parse(t: &str) -> Option<Self> {
        let p: Vec<&str> = t.split(':').collect();
        match p.as_slice() {
            ["cqp", q] => {
                let qp: u32 = q.parse().ok()?;
                (qp <= 51).then_some(Self::Cqp { qp })
            }
            ["vbr", m, x] => {
                let (mean_bps, max_bps): (u32, u32) = (m.parse().ok()?, x.parse().ok()?);
                (mean_bps > 0 && max_bps >= mean_bps).then_some(Self::Vbr { mean_bps, max_bps })
            }
            ["cbr", b] => {
                let bps: u32 = b.parse().ok()?;
                (bps > 0).then_some(Self::Cbr { bps })
            }
            _ => None,
        }
    }
}

/// Largest number of bits per second in any window of `window_100ns` that starts at a packet time; `packets` = (pts, bytes).
#[must_use]
pub fn max_window_bps(packets: &[(i64, usize)], window_100ns: i64) -> f64 {
    let mut best = 0f64;
    let (mut j, mut sum) = (0usize, 0usize);
    for i in 0..packets.len() {
        while j < packets.len() && packets[j].0 < packets[i].0 + window_100ns {
            sum += packets[j].1;
            j += 1;
        }
        best = best.max(sum as f64 * 8.0 / (window_100ns as f64 / 1e7));
        sum -= packets[i].1;
    }
    best
}

fn pack(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

fn err(what: &str, e: &windows::core::Error) -> String {
    format!("{what}: {e}")
}

fn luid_u64(l: (i32, u32)) -> u64 {
    ((l.0 as u32 as u64) << 32) | u64::from(l.1)
}

/// Starts Media Foundation for this process (idempotent; paired `MFShutdown` is intentionally left to process exit).
pub fn startup() -> Result<(), String> {
    use std::sync::OnceLock;
    static R: OnceLock<Result<(), String>> = OnceLock::new();
    R.get_or_init(|| {
        // SAFETY: plain calls; MF_VERSION is the constant of the linked headers. Media Foundation activation needs an
        // initialised COM apartment on the calling thread (multi-threaded: the encoder is driven from one worker thread).
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
            MFStartup(MF_VERSION, 0)
        }
        .map_err(|e| err("MFStartup", &e))
    })
    .clone()
}

fn enumerate_activates(codec: Codec, luid: Option<(i32, u32)>) -> Result<Vec<IMFActivate>, String> {
    startup()?;
    let input = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_NV12,
    };
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: codec.subtype(),
    };
    let mut attrs: Option<IMFAttributes> = None;
    // SAFETY: valid out-pointer; the attribute store is owned by `attrs`.
    unsafe { MFCreateAttributes(&mut attrs, 1) }.map_err(|e| err("MFCreateAttributes", &e))?;
    let attrs = attrs.ok_or("no attributes")?;
    if let Some(l) = luid {
        // SAFETY: valid attribute store.
        unsafe { attrs.SetUINT64(&MFT_ENUM_ADAPTER_LUID, luid_u64(l)) }
            .map_err(|e| err("SetUINT64(LUID)", &e))?;
    }
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut n = 0u32;
    // SAFETY: valid arguments; on success `list` points to `n` activation objects allocated with CoTaskMemAlloc.
    unsafe {
        MFTEnum2(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
            Some(&input),
            Some(&output),
            &attrs,
            &mut list,
            &mut n,
        )
    }
    .map_err(|e| err("MFTEnum2", &e))?;
    let mut v = Vec::new();
    if !list.is_null() {
        // SAFETY: `list` holds `n` valid `Option<IMFActivate>` entries; we take ownership of each by `take()` and free the
        // array itself afterwards (the entries were moved out, so no double release happens).
        unsafe {
            for i in 0..n as usize {
                if let Some(a) = (*list.add(i)).take() {
                    v.push(a);
                }
            }
            CoTaskMemFree(Some(list.cast()));
        }
    }
    Ok(v)
}

fn activate_string(a: &IMFActivate, key: &GUID) -> String {
    let mut p = windows::core::PWSTR::null();
    let mut len = 0u32;
    // SAFETY: valid activation object; on success `p` points to a CoTaskMem string of `len` characters.
    unsafe {
        if a.GetAllocatedString(key, &mut p, &mut len).is_ok() && !p.is_null() {
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p.0, len as usize));
            CoTaskMemFree(Some(p.0.cast()));
            return s;
        }
    }
    String::new()
}

/// Lists the hardware encoder MFTs for `codec` (restricted to the adapter `luid` when given).
pub fn list_hardware(codec: Codec, luid: Option<(i32, u32)>) -> Result<Vec<MftInfo>, String> {
    Ok(enumerate_activates(codec, luid)?
        .iter()
        .map(|a| MftInfo {
            name: activate_string(a, &MFT_FRIENDLY_NAME_Attribute),
            vendor: activate_string(a, &MFT_ENUM_HARDWARE_VENDOR_ID_Attribute),
            luid,
        })
        .collect())
}

fn variant_u32(v: u32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_UI4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { ulVal: v },
            }),
        },
    }
}

fn variant_u64(v: u64) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_UI8,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { ullVal: v },
            }),
        },
    }
}

/// Text of a numeric VARIANT returned by `ICodecAPI::GetValue` (other types are named by their `vt`).
fn variant_text(v: &VARIANT) -> String {
    // SAFETY: the union member is chosen by the `vt` tag that the callee wrote; only plain integers are read.
    unsafe {
        let inner = &v.Anonymous.Anonymous;
        match inner.vt {
            t if t == VT_UI4 => inner.Anonymous.ulVal.to_string(),
            t if t == VT_UI8 => inner.Anonymous.ullVal.to_string(),
            t if t == VT_I4 => inner.Anonymous.lVal.to_string(),
            t => format!("vt={}", t.0),
        }
    }
}

fn set_u32(api: &ICodecAPI, key: &GUID, v: u32) -> Result<(), String> {
    let var = variant_u32(v);
    // SAFETY: valid interface; `var` is a live VARIANT of type VT_UI4.
    unsafe { api.SetValue(key, &var) }.map_err(|e| err("ICodecAPI::SetValue", &e))
}

fn set_u64(api: &ICodecAPI, key: &GUID, v: u64) -> Result<(), String> {
    let var = variant_u64(v);
    // SAFETY: valid interface; `var` is a live VARIANT of type VT_UI8.
    unsafe { api.SetValue(key, &var) }.map_err(|e| err("ICodecAPI::SetValue", &e))
}

fn media_type(
    cfg: &EncoderConfig,
    subtype: GUID,
    bitrate: Option<u32>,
) -> Result<IMFMediaType, String> {
    // SAFETY: plain calls on a freshly created media type; all values are plain integers/GUIDs.
    unsafe {
        let t = MFCreateMediaType().map_err(|e| err("MFCreateMediaType", &e))?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|e| err("MAJOR_TYPE", &e))?;
        t.SetGUID(&MF_MT_SUBTYPE, &subtype)
            .map_err(|e| err("SUBTYPE", &e))?;
        if let Some(b) = bitrate {
            t.SetUINT32(&MF_MT_AVG_BITRATE, b)
                .map_err(|e| err("AVG_BITRATE", &e))?;
        }
        t.SetUINT64(&MF_MT_FRAME_SIZE, pack(cfg.width, cfg.height))
            .map_err(|e| err("FRAME_SIZE", &e))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pack(cfg.fps.0, cfg.fps.1))
            .map_err(|e| err("FRAME_RATE", &e))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))
            .map_err(|e| err("PAR", &e))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(|e| err("INTERLACE", &e))?;
        if bitrate.is_some() {
            let profile = match cfg.codec {
                Codec::H264 => 100u32, // eAVEncH264VProfile_High
                Codec::Hevc => 1u32,   // eAVEncH265VProfile_Main_420_8
            };
            t.SetUINT32(&MF_MT_MPEG2_PROFILE, profile)
                .map_err(|e| err("PROFILE", &e))?;
        }
        Ok(t)
    }
}

/// The hardware encoder.
pub struct MfEncoder {
    mft: IMFTransform,
    events: IMFMediaEventGenerator,
    activate: IMFActivate,
    _manager: IMFDXGIDeviceManager,
    provides_samples: bool,
    out_size: u32,
    need_input: u32,
    drained: bool,
    in_flight: u64,
    /// Name of the MFT in use.
    pub mft_name: String,
    /// Counters.
    pub stats: EncStats,
    /// What the driver reported back for the rate-control properties (name = value text).
    pub applied: Vec<(String, String)>,
    /// Time the LAST `submit` waited for `NeedInput` (microseconds).
    pub last_submit_wait_us: u64,
    pending: Vec<Packet>,
}

impl std::fmt::Debug for MfEncoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MfEncoder")
            .field("mft", &self.mft_name)
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

impl MfEncoder {
    /// Creates and starts a hardware encoder that reads textures of `device`.
    pub fn new(device: &ID3D11Device, cfg: &EncoderConfig) -> Result<Self, String> {
        let acts = enumerate_activates(cfg.codec, cfg.luid)?;
        let want = cfg.vendor_id.map(|v| format!("VEN_{v:04X}"));
        let mut candidates: Vec<IMFActivate> = acts
            .into_iter()
            .filter(|a| {
                want.as_ref().is_none_or(|w| {
                    activate_string(a, &MFT_ENUM_HARDWARE_VENDOR_ID_Attribute)
                        .eq_ignore_ascii_case(w)
                })
            })
            .collect();
        if candidates.is_empty() {
            return Err(format!(
                "no hardware {} encoder MFT for vendor {} (no software fallback is used)",
                cfg.codec.name(),
                want.unwrap_or_else(|| "any".into())
            ));
        }
        // several MFT registrations can exist for one vendor (e.g. one per adapter instance): try them in order
        let mut errors = Vec::new();
        while !candidates.is_empty() {
            let activate = candidates.remove(0);
            match Self::start(device, cfg, activate) {
                Ok(e) => return Ok(e),
                Err(e) => errors.push(e),
            }
        }
        Err(format!(
            "no hardware encoder could be started: {}",
            errors.join(" | ")
        ))
    }

    #[allow(clippy::too_many_lines)] // one linear start-up sequence
    fn start(
        device: &ID3D11Device,
        cfg: &EncoderConfig,
        activate: IMFActivate,
    ) -> Result<Self, String> {
        let mft_name = activate_string(&activate, &MFT_FRIENDLY_NAME_Attribute);
        // SAFETY: valid activation object; the MFT is owned by the result and shut down in `Drop`.
        let mft: IMFTransform =
            unsafe { activate.ActivateObject() }.map_err(|e| err("ActivateObject", &e))?;
        // SAFETY: valid MFT; attribute store of the transform.
        unsafe {
            let attrs = mft.GetAttributes().map_err(|e| err("GetAttributes", &e))?;
            attrs
                .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                .map_err(|e| err("ASYNC_UNLOCK", &e))?;
        }
        // The immediate context is shared with the MFT: multithread protection is required.
        if let Ok(mt) = device.cast::<ID3D10Multithread>() {
            // SAFETY: valid interface.
            let _ = unsafe { mt.SetMultithreadProtected(true) };
        }
        let mut token = 0u32;
        let mut mgr: Option<IMFDXGIDeviceManager> = None;
        // SAFETY: valid out-pointers; the manager is owned by `mgr`.
        unsafe { MFCreateDXGIDeviceManager(&mut token, &mut mgr) }
            .map_err(|e| err("MFCreateDXGIDeviceManager", &e))?;
        let manager = mgr.ok_or("no device manager")?;
        // SAFETY: valid manager and device.
        unsafe { manager.ResetDevice(device, token) }.map_err(|e| err("ResetDevice", &e))?;
        // SAFETY: the manager pointer stays alive for the lifetime of the encoder (stored in `_manager`).
        unsafe { mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize) }
            .map_err(|e| {
                err(
                    "SET_D3D_MANAGER (the MFT is not D3D11-aware for this device)",
                    &e,
                )
            })?;

        let bitrate = match cfg.rc {
            RateControl::Cqp { .. } => 20_000_000,
            RateControl::Vbr { mean_bps, .. } => mean_bps,
            RateControl::Cbr { bps } => bps,
        };
        // 1) output type, 2) codec properties, 3) input type (documented order; the properties must precede SetOutputType
        // for some of them, so they are applied before the media types)
        let api: ICodecAPI = mft.cast().map_err(|e| err("ICodecAPI", &e))?;
        let mut applied = Vec::new();
        let mode = match cfg.rc {
            RateControl::Cqp { .. } => eAVEncCommonRateControlMode_Quality,
            RateControl::Vbr { .. } => eAVEncCommonRateControlMode_PeakConstrainedVBR,
            RateControl::Cbr { .. } => eAVEncCommonRateControlMode_CBR,
        };
        set_u32(&api, &CODECAPI_AVEncCommonRateControlMode, mode.0 as u32)?;
        match cfg.rc {
            RateControl::Cqp { qp } => {
                set_u32(&api, &CODECAPI_AVEncVideoEncodeQP, qp)?;
                // the QP value is documented as a 64-bit property (three QPs packed: I, P, B); try the packed form too
                let packed = u64::from(qp) | (u64::from(qp) << 16) | (u64::from(qp) << 32);
                let _ = set_u64(&api, &CODECAPI_AVEncVideoEncodeQP, packed);
            }
            RateControl::Vbr { mean_bps, max_bps } => {
                set_u32(&api, &CODECAPI_AVEncCommonMeanBitRate, mean_bps)?;
                set_u32(&api, &CODECAPI_AVEncCommonMaxBitRate, max_bps)?;
            }
            RateControl::Cbr { bps } => {
                set_u32(&api, &CODECAPI_AVEncCommonMeanBitRate, bps)?;
            }
        }
        if cfg.gop > 0 {
            set_u32(&api, &CODECAPI_AVEncMPVGOPSize, cfg.gop)?;
        }
        let _ = set_u32(&api, &CODECAPI_AVEncMPVDefaultBPictureCount, cfg.b_frames);
        let _ = set_u32(&api, &CODECAPI_AVLowLatencyMode, u32::from(cfg.low_latency));
        let out_t = media_type(cfg, cfg.codec.subtype(), Some(bitrate))?;
        let in_t = media_type(cfg, MFVideoFormat_NV12, None)?;
        // SAFETY: valid MFT and media types.
        unsafe {
            mft.SetOutputType(0, &out_t, 0)
                .map_err(|e| err("SetOutputType", &e))?;
            mft.SetInputType(0, &in_t, 0)
                .map_err(|e| err("SetInputType (NV12)", &e))?;
        }
        // read back what the driver reports (GetValue) so the report states the ACTUAL state, not the request
        for (n, key) in [
            ("RateControlMode", CODECAPI_AVEncCommonRateControlMode),
            ("MeanBitRate", CODECAPI_AVEncCommonMeanBitRate),
            ("MaxBitRate", CODECAPI_AVEncCommonMaxBitRate),
            ("EncodeQP", CODECAPI_AVEncVideoEncodeQP),
            ("GOPSize", CODECAPI_AVEncMPVGOPSize),
            ("BPictureCount", CODECAPI_AVEncMPVDefaultBPictureCount),
        ] {
            // SAFETY: valid interface; the returned VARIANT is owned and converted to text.
            let t = match unsafe { api.GetValue(&key) } {
                Ok(v) => variant_text(&v),
                Err(e) => format!("unavailable ({e})"),
            };
            applied.push((n.to_string(), t));
        }
        // SAFETY: valid MFT.
        let info =
            unsafe { mft.GetOutputStreamInfo(0) }.map_err(|e| err("GetOutputStreamInfo", &e))?;
        let events: IMFMediaEventGenerator =
            mft.cast().map_err(|e| err("IMFMediaEventGenerator", &e))?;
        // SAFETY: valid MFT; documented start-up messages.
        unsafe {
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .map_err(|e| err("BEGIN_STREAMING", &e))?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                .map_err(|e| err("START_OF_STREAM", &e))?;
        }
        let _ = HANDLE::default();
        Ok(Self {
            mft,
            events,
            activate,
            _manager: manager,
            provides_samples: info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0,
            out_size: info.cbSize.max(1 << 20),
            need_input: 0,
            drained: false,
            in_flight: 0,
            mft_name,
            stats: EncStats::default(),
            applied,
            last_submit_wait_us: 0,
            pending: Vec::new(),
        })
    }

    /// Handles all events that are available now (never blocks). Packets are appended to the internal list (see [`Self::take_packets`]).
    pub fn pump(&mut self) -> Result<(), String> {
        loop {
            // SAFETY: valid event generator; NO_WAIT returns MF_E_NO_EVENTS_AVAILABLE when the queue is empty.
            let ev = match unsafe { self.events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
                Ok(e) => e,
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => return Ok(()),
                Err(e) => return Err(err("GetEvent", &e)),
            };
            // SAFETY: valid event object.
            let kind = unsafe { ev.GetType() }.map_err(|e| err("GetType", &e))?;
            if kind == METransformNeedInput.0 as u32 {
                self.need_input += 1;
            } else if kind == METransformHaveOutput.0 as u32 {
                self.read_output()?;
            } else if kind == METransformDrainComplete.0 as u32 {
                self.drained = true;
            } else if kind == MEError.0 as u32 {
                // SAFETY: valid event object.
                let hr = unsafe { ev.GetStatus() }.map(|h| h.0).unwrap_or(0);
                return Err(format!(
                    "MEError event from the encoder (HRESULT 0x{:08X})",
                    hr as u32
                ));
            }
        }
    }

    fn read_output(&mut self) -> Result<(), String> {
        let mut buf = MFT_OUTPUT_DATA_BUFFER {
            dwStreamID: 0,
            ..Default::default()
        };
        if !self.provides_samples {
            // SAFETY: plain allocations owned by the sample.
            unsafe {
                let s = MFCreateSample().map_err(|e| err("MFCreateSample", &e))?;
                let b = MFCreateMemoryBuffer(self.out_size)
                    .map_err(|e| err("MFCreateMemoryBuffer", &e))?;
                s.AddBuffer(&b).map_err(|e| err("AddBuffer", &e))?;
                buf.pSample = std::mem::ManuallyDrop::new(Some(s));
            }
        }
        let mut status = 0u32;
        // SAFETY: valid MFT and output buffer descriptor; called only after METransformHaveOutput.
        let r = unsafe {
            self.mft
                .ProcessOutput(0, std::slice::from_mut(&mut buf), &mut status)
        };
        let sample = std::mem::ManuallyDrop::into_inner(std::mem::take(&mut buf.pSample));
        drop(std::mem::ManuallyDrop::into_inner(std::mem::take(
            &mut buf.pEvents,
        )));
        match r {
            Ok(()) => {}
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                // SAFETY: valid MFT; adopt the new output type offered by the MFT.
                unsafe {
                    let t = self
                        .mft
                        .GetOutputAvailableType(0, 0)
                        .map_err(|e| err("GetOutputAvailableType", &e))?;
                    self.mft
                        .SetOutputType(0, &t, 0)
                        .map_err(|e| err("SetOutputType (stream change)", &e))?;
                }
                return Ok(());
            }
            Err(e) => return Err(err("ProcessOutput", &e)),
        }
        let Some(sample) = sample else { return Ok(()) };
        // SAFETY: valid sample; the buffer is locked only for the copy and unlocked on every path.
        let (data, pts, dur, key) = unsafe {
            let pts = sample.GetSampleTime().unwrap_or(0);
            let dur = sample.GetSampleDuration().unwrap_or(0);
            let key = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
            let b = sample
                .ConvertToContiguousBuffer()
                .map_err(|e| err("ConvertToContiguousBuffer", &e))?;
            let (mut p, mut max, mut cur) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
            b.Lock(&mut p, Some(&mut max), Some(&mut cur))
                .map_err(|e| err("Lock", &e))?;
            let v = std::slice::from_raw_parts(p, cur as usize).to_vec();
            let _ = b.Unlock();
            (v, pts, dur, key)
        };
        self.stats.outputs += 1;
        self.stats.bytes += data.len() as u64;
        if key {
            self.stats.keys += 1;
        }
        self.in_flight = self.in_flight.saturating_sub(1);
        self.pending.push(Packet {
            pts_100ns: pts,
            dur_100ns: dur,
            key,
            data,
        });
        Ok(())
    }

    /// Takes the packets received so far.
    pub fn take_packets(&mut self) -> Vec<Packet> {
        std::mem::take(&mut self.pending)
    }

    /// Waits (bounded) until the encoder has asked for its first input, so that the first real frame is not refused while the
    /// hardware session is still starting. Returns whether the encoder is ready.
    pub fn wait_ready(&mut self, timeout: Duration) -> bool {
        let t0 = Instant::now();
        while self.need_input == 0 && t0.elapsed() < timeout {
            if self.pump().is_err() {
                return false;
            }
            std::thread::sleep(Duration::from_micros(500));
        }
        self.need_input > 0
    }

    /// Frames submitted and not yet returned as packets.
    #[must_use]
    pub fn in_flight(&self) -> u64 {
        self.in_flight
    }

    /// Submits one NV12 texture. Waits up to `wait` for the encoder to ask for input; returns `Ok(false)` (and counts a refusal)
    /// when it did not — the caller applies its overload policy. The texture must not be reused until the packet of this frame
    /// (or a later one) has been returned (see the ring-size rule in docs/adr/0009).
    pub fn submit(
        &mut self,
        tex: &ID3D11Texture2D,
        pts_100ns: i64,
        dur_100ns: i64,
        wait: Duration,
    ) -> Result<bool, String> {
        let t0 = Instant::now();
        self.pump()?;
        while self.need_input == 0 {
            if t0.elapsed() >= wait {
                self.stats.refused += 1;
                self.stats.wait_us += t0.elapsed().as_micros() as u64;
                self.last_submit_wait_us = t0.elapsed().as_micros() as u64;
                return Ok(false);
            }
            std::thread::sleep(Duration::from_micros(500));
            self.pump()?;
        }
        self.stats.wait_us += t0.elapsed().as_micros() as u64;
        self.last_submit_wait_us = t0.elapsed().as_micros() as u64;
        let t1 = Instant::now();
        // SAFETY: valid texture of the encoder's device; the DXGI buffer wraps it without a copy; the sample is released after
        // `ProcessInput` returns (the MFT keeps its own reference while it needs the surface).
        unsafe {
            let buf = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, tex, 0, false)
                .map_err(|e| err("MFCreateDXGISurfaceBuffer", &e))?;
            let len = buf
                .cast::<IMF2DBuffer>()
                .ok()
                .and_then(|b| b.GetContiguousLength().ok())
                .unwrap_or(0);
            if len > 0 {
                let _ = buf.SetCurrentLength(len);
            }
            let s = MFCreateSample().map_err(|e| err("MFCreateSample", &e))?;
            s.AddBuffer(&buf).map_err(|e| err("AddBuffer", &e))?;
            s.SetSampleTime(pts_100ns)
                .map_err(|e| err("SetSampleTime", &e))?;
            s.SetSampleDuration(dur_100ns)
                .map_err(|e| err("SetSampleDuration", &e))?;
            self.mft
                .ProcessInput(0, &s, 0)
                .map_err(|e| err("ProcessInput", &e))?;
        }
        self.need_input -= 1;
        self.stats.inputs += 1;
        self.in_flight += 1;
        self.stats.max_in_flight = self.stats.max_in_flight.max(self.in_flight);
        self.stats.input_us += t1.elapsed().as_micros() as u64;
        Ok(true)
    }

    /// Drains the encoder: every submitted frame yields its packet before this returns, or the call fails after `timeout`.
    pub fn drain(&mut self, timeout: Duration) -> Result<(), String> {
        // SAFETY: valid MFT; documented message.
        unsafe { self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0) }
            .map_err(|e| err("COMMAND_DRAIN", &e))?;
        let t0 = Instant::now();
        self.drained = false;
        while !self.drained {
            if t0.elapsed() >= timeout {
                return Err(format!(
                    "drain timeout after {} ms ({} frames in flight)",
                    timeout.as_millis(),
                    self.in_flight
                ));
            }
            self.pump()?;
            std::thread::sleep(Duration::from_micros(500));
        }
        self.pump()
    }
}

impl Drop for MfEncoder {
    fn drop(&mut self) {
        // SAFETY: valid MFT; flush drops anything still held, then the activation object shuts the MFT down. The MFT is not
        // used after this point.
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.activate.ShutdownObject();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing_and_luid_helpers() {
        assert_eq!(pack(1920, 1080), (1920u64 << 32) | 1080);
        assert_eq!(luid_u64((0, 0x1159D)), 0x1159D);
        assert_eq!(luid_u64((-1, 5)), (0xFFFF_FFFFu64 << 32) | 5);
    }

    #[test]
    fn low_latency_default_is_off_only_for_amd() {
        assert!(!default_low_latency(0x1002));
        assert!(default_low_latency(0x10DE));
        assert!(default_low_latency(0x8086));
    }

    #[test]
    fn size_gate_writes_only_whole_packets_that_fit_and_never_reopens() {
        let mut g = SizeGate::new(100);
        assert!(g.admit(60));
        assert!(g.admit(40), "exactly at the limit is allowed");
        assert_eq!(g.written(), 100);
        assert!(!g.is_closed());
        assert!(!g.admit(1), "one byte over the limit is refused");
        assert!(g.is_closed());
        assert!(!g.admit(0), "closed stays closed even for an empty packet");
        assert_eq!(
            (g.written(), g.discarded_packets, g.discarded_bytes),
            (100, 2, 1)
        );
        // a later SMALLER packet must not be written after a larger one was refused (no hole in the stream)
        let mut h = SizeGate::new(100);
        assert!(h.admit(90));
        assert!(!h.admit(20));
        assert!(
            !h.admit(5),
            "5 bytes would fit, but the stream already lost a packet"
        );
        assert_eq!(h.written(), 90);
    }

    #[test]
    fn size_gate_boundaries_and_overflow() {
        let mut z = SizeGate::new(0);
        assert!(!z.admit(1));
        let mut m = SizeGate::new(u64::MAX);
        assert!(m.admit(1 << 40));
        let mut n = SizeGate::new(10);
        assert!(n.admit(10));
        assert_eq!(n.written(), 10);
        // arithmetic overflow must refuse, not wrap
        let mut o = SizeGate::new(u64::MAX);
        assert!(o.admit(1 << 40));
        o.written = u64::MAX - 1;
        assert!(!o.admit(2));
    }

    #[test]
    fn rate_control_parsing_accepts_valid_and_rejects_invalid_requests() {
        assert_eq!(
            RateControl::parse("cqp:23"),
            Some(RateControl::Cqp { qp: 23 })
        );
        assert_eq!(
            RateControl::parse("vbr:20000000:30000000"),
            Some(RateControl::Vbr {
                mean_bps: 20_000_000,
                max_bps: 30_000_000
            })
        );
        assert_eq!(
            RateControl::parse("cbr:20000000"),
            Some(RateControl::Cbr { bps: 20_000_000 })
        );
        for bad in [
            "",
            "cqp",
            "cqp:99",
            "cqp:x",
            "vbr:20000000",
            "vbr:30000000:20000000",
            "vbr:0:0",
            "cbr:0",
            "cbr:-1",
            "abr:1",
            "cqp:23:1",
        ] {
            assert_eq!(RateControl::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn window_bitrate_finds_the_densest_second() {
        let mut v: Vec<(i64, usize)> = (0..60).map(|i| (i * 1_000_000 / 6, 1000)).collect();
        v.extend((0..60).map(|i| (10_000_000 + i * 1_000_000 / 6, 5000)));
        let w = max_window_bps(&v, 10_000_000);
        assert!((w - 60.0 * 5000.0 * 8.0).abs() < 1.0, "{w}");
        assert_eq!(max_window_bps(&[], 10_000_000), 0.0);
        let all = max_window_bps(&v, 100_000_000);
        assert!(
            (all - (60.0 * 1000.0 + 60.0 * 5000.0) * 8.0 / 10.0).abs() < 1.0,
            "{all}"
        );
    }

    #[test]
    fn codec_and_rate_control_names() {
        assert_eq!(Codec::parse("h264"), Some(Codec::H264));
        assert_eq!(Codec::parse("hevc"), Some(Codec::Hevc));
        assert_eq!(Codec::parse("av1"), None);
        assert_eq!(RateControl::Cqp { qp: 23 }.name(), "CQP");
        assert_eq!(
            RateControl::Vbr {
                mean_bps: 1,
                max_bps: 2
            }
            .name(),
            "VBR"
        );
        assert_eq!(RateControl::Cbr { bps: 1 }.name(), "CBR");
    }
}
