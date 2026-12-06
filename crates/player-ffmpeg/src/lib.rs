//! Alternative decoder backend of the MomentForge player: FFmpeg (LGPL shared build, loaded dynamically) behind the SAME player model as Media
//! Foundation: video through `playback_poc::media::FrameSource` (so the player's seek selector, stale-frame rejection, bounded queues and presenter
//! are shared), audio through `player::TrackSource` (so mute/gain/mixer/clock are shared).
//!
//! * Explicit selection only: nothing here is used unless the caller picks the backend; there is no silent fallback between backends.
//! * Hardware decode: D3D11VA on the application's own D3D11 device. Output frames stay in D3D11 texture arrays (no CPU copy of pictures); a frame
//!   keeps its decoder surface reserved until it is dropped (`FrameOwner`). With [`HwMode::Preferred`] a software decode is allowed and COUNTED
//!   (`system_memory` frames); with [`HwMode::Required`] it is an error.
//! * Time: clip time = the container's presentation time (PTS, 100 ns). `ClipProbe::start` tells when the container timeline starts.
//! * Everything is bounded: one packet, one decoded frame per call, the player's frame channel (3 frames) and the extra decoder surfaces below.

pub mod ffi;
mod loadcheck;
pub mod mux;
pub mod sha256;

use std::ffi::{CString, c_int};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ffi::{Api, NOPTS, Ptr, off, rd, to_hns, wr};
use playback_poc::media::{FrameOwner, FrameSource, Gpu, HwEvidence, VFrame};
use player::{AudioBlock, TrackSource};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::core::Interface;

/// Decoder surfaces reserved beyond the codec's own need (frames waiting in the player's channel, being presented, or held by a seek).
const EXTRA_HW_FRAMES: i32 = 8;
/// Output of the audio converter: the mixer's fixed format.
const OUT_RATE: i32 = 48_000;
/// `D3D11_BIND_SHADER_RESOURCE`: lets the video processor read the decoder texture like the textures of the Media Foundation decoder.
const D3D11_BIND_SHADER_RESOURCE: u32 = 0x8;

/// Hardware decode policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HwMode {
    /// D3D11VA only: a software decode is an error.
    Required,
    /// D3D11VA when possible; otherwise software decode, counted as system-memory frames (not presentable by the GPU presenter).
    Preferred,
    /// Software only (comparison).
    Software,
}

/// Options of the backend.
#[derive(Debug, Clone)]
pub struct FfmpegOptions {
    /// Folder with `avutil-60.dll`, `swresample-6.dll`, `avcodec-62.dll`, `avformat-62.dll` (outside the repository).
    pub dir: PathBuf,
    /// Hardware decode policy.
    pub hw: HwMode,
}

/// Video stream facts.
#[derive(Debug, Clone)]
pub struct VideoProbe {
    /// Stream index in the container.
    pub stream: i32,
    /// Picture size.
    pub size: (u32, u32),
    /// Frame rate as the container states it (numerator, denominator).
    pub fps: (u32, u32),
    /// Codec name.
    pub codec: String,
    /// FFmpeg codec id.
    pub codec_id: i32,
}

/// Audio stream facts.
#[derive(Debug, Clone)]
pub struct AudioProbe {
    /// Stream index in the container.
    pub stream: i32,
    /// Position among the audio streams.
    pub ordinal: usize,
    /// Container stream/track id.
    pub id: u64,
    /// Codec name.
    pub codec: String,
    /// Channels as stated.
    pub channels: u32,
    /// Sample rate as stated.
    pub rate: u32,
    /// Name written by the recorder (title or handler name), if any.
    pub name: Option<String>,
    /// Language tag, if any (not "und").
    pub language: Option<String>,
    /// Presentation time of the first packet of the track (100 ns, container timeline): the explicit start offset of the track. `None` = not
    /// found within the first packets (never replaced by 0).
    pub start: Option<i64>,
}

/// Everything the player needs to know about a clip before opening decoders.
#[derive(Debug, Clone)]
pub struct ClipProbe {
    /// Container duration (100 ns, 0 when unknown).
    pub duration: i64,
    /// Start of the container timeline (100 ns, 0 when not stated).
    pub start: i64,
    /// First video stream.
    pub video: Option<VideoProbe>,
    /// Audio streams in container order.
    pub audio: Vec<AudioProbe>,
}

/// The loaded FFmpeg.
#[derive(Debug, Clone)]
pub struct Ffmpeg {
    api: Arc<Api>,
    hw: HwMode,
}

/// Options of every input opened by this crate: local files only, MP4/MOV and Matroska/WebM only.
pub(crate) const OPEN_OPTIONS: &[(&str, &str)] = &[
    ("protocol_whitelist", "file"),
    ("format_whitelist", "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm"),
];

/// An opened demuxer. Used by one thread at a time.
#[derive(Debug)]
struct Fmt {
    api: Arc<Api>,
    p: Ptr,
}

// SAFETY: an `AVFormatContext` has no thread affinity; the owner (a decode thread) is the only one that touches it, and it is moved there before use.
unsafe impl Send for Fmt {}

impl Fmt {
    fn open(api: &Arc<Api>, path: &str) -> Result<Self, String> {
        let c = CString::new(path).map_err(|_| "path contains NUL".to_string())?;
        let mut p: Ptr = std::ptr::null_mut();
        // Input protocols and containers are restricted: a local file in MP4/MOV or Matroska/WebM only. Without this a playlist or a crafted file could
        // make FFmpeg open network or other protocols (input-protocol hardening, Task 013).
        let mut opts: Ptr = std::ptr::null_mut();
        for (k, v) in OPEN_OPTIONS {
            let (k, v) = (
                CString::new(*k).unwrap_or_default(),
                CString::new(*v).unwrap_or_default(),
            );
            // SAFETY: `opts` is a valid out-pointer to a (possibly null) dictionary; key and value are NUL-terminated and copied by FFmpeg (flags 0).
            let r = unsafe { (api.av_dict_set)(&mut opts, k.as_ptr(), v.as_ptr(), 0) };
            if r < 0 {
                // SAFETY: `opts` is null or a dictionary created above.
                unsafe { (api.av_dict_free)(&mut opts) };
                return Err(format!("av_dict_set: {}", api.err(r)));
            }
        }
        // SAFETY: valid out-pointer, NUL-terminated UTF-8 path, no forced format; `opts` is a valid dictionary: avformat_open_input consumes the entries it
        // knows and leaves the rest, which are freed below; on failure FFmpeg frees the context and leaves `p` null.
        let r = unsafe {
            (api.avformat_open_input)(&mut p, c.as_ptr(), std::ptr::null_mut(), &mut opts)
        };
        // SAFETY: `opts` is null or the dictionary with the entries FFmpeg did not use.
        unsafe { (api.av_dict_free)(&mut opts) };
        if r < 0 {
            return Err(format!("avformat_open_input: {}", api.err(r)));
        }
        let f = Fmt {
            api: Arc::clone(api),
            p,
        };
        // SAFETY: `f.p` is the context just opened.
        let r = unsafe { (api.avformat_find_stream_info)(f.p, std::ptr::null_mut()) };
        if r < 0 {
            return Err(format!("avformat_find_stream_info: {}", api.err(r)));
        }
        Ok(f)
    }

    fn nb_streams(&self) -> usize {
        // SAFETY: `self.p` is a live AVFormatContext of the supported ABI.
        unsafe { rd::<u32>(self.p.cast(), off::FMT_NB_STREAMS) as usize }
    }

    fn stream(&self, i: usize) -> Ptr {
        // SAFETY: `i < nb_streams` is the caller's contract; `streams` is an array of `nb_streams` valid pointers owned by the context.
        unsafe {
            let arr: *const Ptr = rd(self.p.cast(), off::FMT_STREAMS);
            *arr.add(i)
        }
    }

    fn duration_hns(&self) -> i64 {
        // SAFETY: live context; `duration` is in AV_TIME_BASE (µs) units or AV_NOPTS_VALUE.
        let d: i64 = unsafe { rd(self.p.cast(), off::FMT_DURATION) };
        if d == NOPTS || d < 0 { 0 } else { d * 10 }
    }

    fn start_hns(&self) -> i64 {
        // SAFETY: live context; `start_time` is in µs or AV_NOPTS_VALUE.
        let d: i64 = unsafe { rd(self.p.cast(), off::FMT_START_TIME) };
        if d == NOPTS { 0 } else { d * 10 }
    }

    fn seek(&mut self, stream: i32, ts: i64) -> Result<(), String> {
        // SAFETY: live context; the stream index belongs to it; the timestamp is in that stream's time base.
        let r = unsafe { (self.api.av_seek_frame)(self.p, stream, ts, ffi::SEEK_BACKWARD) };
        if r < 0 {
            return Err(format!("av_seek_frame: {}", self.api.err(r)));
        }
        Ok(())
    }
}

impl Drop for Fmt {
    fn drop(&mut self) {
        // SAFETY: closes the context exactly once and nulls the pointer.
        unsafe { (self.api.avformat_close_input)(&mut self.p) };
    }
}

/// One reusable packet.
#[derive(Debug)]
struct Pkt {
    api: Arc<Api>,
    p: Ptr,
}

impl Pkt {
    fn new(api: &Arc<Api>) -> Result<Self, String> {
        // SAFETY: allocates an empty packet (or null).
        let p = unsafe { (api.av_packet_alloc)() };
        if p.is_null() {
            return Err("av_packet_alloc failed".into());
        }
        Ok(Pkt {
            api: Arc::clone(api),
            p,
        })
    }
}

impl Drop for Pkt {
    fn drop(&mut self) {
        // SAFETY: frees the packet (and any data it still references) exactly once.
        unsafe { (self.api.av_packet_free)(&mut self.p) };
    }
}

// SAFETY: a packet is plain memory owned by its holder.
unsafe impl Send for Pkt {}

/// A decoded `AVFrame`; it keeps the decoder surface reserved until dropped.
#[derive(Debug)]
struct AvFrame {
    api: Arc<Api>,
    p: Ptr,
}

impl AvFrame {
    fn alloc(api: &Arc<Api>) -> Result<Self, String> {
        // SAFETY: allocates an empty frame (or null).
        let p = unsafe { (api.av_frame_alloc)() };
        if p.is_null() {
            return Err("av_frame_alloc failed".into());
        }
        Ok(AvFrame {
            api: Arc::clone(api),
            p,
        })
    }
}

impl Drop for AvFrame {
    fn drop(&mut self) {
        // SAFETY: unreferences the frame's buffers (returning a hardware surface to the pool) and frees it, exactly once.
        unsafe { (self.api.av_frame_free)(&mut self.p) };
    }
}

/// A codec context (+ the hardware device reference it was opened with).
#[derive(Debug)]
struct Dec {
    api: Arc<Api>,
    ctx: Ptr,
    hwdev: Ptr,
}

// SAFETY: a codec context has no thread affinity and is only used by the thread that owns the source.
unsafe impl Send for Dec {}

enum Recv {
    Frame(AvFrame),
    Again,
    Eof,
}

impl Dec {
    fn open(api: &Arc<Api>, stream: Ptr, gpu: Option<&Gpu>) -> Result<Self, String> {
        // SAFETY: `stream` is a valid AVStream of an open context; its codec parameters are read-only inputs.
        let (par, tb) = unsafe {
            let par: Ptr = rd(stream.cast(), off::STREAM_CODECPAR);
            let tb: [i32; 2] = rd(stream.cast(), off::STREAM_TIME_BASE);
            (par, tb)
        };
        // SAFETY: `par` is a valid AVCodecParameters.
        let id: c_int = unsafe { rd(par.cast(), off::PAR_CODEC_ID) };
        // SAFETY: plain lookup.
        let codec = unsafe { (api.avcodec_find_decoder)(id) };
        if codec.is_null() {
            return Err(format!("FFmpeg has no decoder for {}", api.codec_name(id)));
        }
        // SAFETY: allocates a context for `codec`.
        let ctx = unsafe { (api.avcodec_alloc_context3)(codec) };
        if ctx.is_null() {
            return Err("avcodec_alloc_context3 failed".into());
        }
        let mut d = Dec {
            api: Arc::clone(api),
            ctx,
            hwdev: std::ptr::null_mut(),
        };
        // SAFETY: both pointers valid; copies the stream parameters into the context.
        let r = unsafe { (api.avcodec_parameters_to_context)(ctx, par) };
        if r < 0 {
            return Err(format!("avcodec_parameters_to_context: {}", api.err(r)));
        }
        // SAFETY: `ctx` is a context that is not opened yet (fields may be written); the offsets are those of the supported ABI.
        unsafe {
            wr::<[i32; 2]>(ctx.cast(), off::CTX_PKT_TIMEBASE, tb);
        }
        if let Some(g) = gpu {
            d.hwdev = hw_device(api, g)?;
            // SAFETY: not opened yet. `hw_device_ctx` of the codec context owns ONE reference, so it gets its own counted reference to the device
            // buffer (`av_buffer_ref`); `Dec::hwdev` keeps ours. The offsets are those of the supported ABI.
            unsafe {
                let r2 = (api.av_buffer_ref)(d.hwdev);
                if r2.is_null() {
                    return Err("av_buffer_ref failed".into());
                }
                wr::<Ptr>(ctx.cast(), off::CTX_HW_DEVICE_CTX, r2);
                wr::<i32>(ctx.cast(), off::CTX_EXTRA_HW_FRAMES, EXTRA_HW_FRAMES);
                wr::<i32>(ctx.cast(), off::CTX_THREAD_COUNT, 1);
            }
        }
        // SAFETY: valid context and codec; no options dictionary.
        let r = unsafe { (api.avcodec_open2)(ctx, codec, std::ptr::null_mut()) };
        if r < 0 {
            return Err(format!("avcodec_open2: {}", api.err(r)));
        }
        Ok(d)
    }

    fn send(&mut self, pkt: Ptr) -> Result<(), String> {
        // SAFETY: valid opened context; `pkt` is a packet (null = drain request).
        let r = unsafe { (self.api.avcodec_send_packet)(self.ctx, pkt) };
        if r < 0 && r != ffi::AVERROR_EAGAIN && r != ffi::AVERROR_EOF {
            return Err(format!("avcodec_send_packet: {}", self.api.err(r)));
        }
        Ok(())
    }

    fn receive(&mut self) -> Result<Recv, String> {
        let f = AvFrame::alloc(&self.api)?;
        // SAFETY: valid opened context and an empty frame.
        let r = unsafe { (self.api.avcodec_receive_frame)(self.ctx, f.p) };
        match r {
            0 => Ok(Recv::Frame(f)),
            ffi::AVERROR_EAGAIN => Ok(Recv::Again),
            ffi::AVERROR_EOF => Ok(Recv::Eof),
            e => Err(format!("avcodec_receive_frame: {}", self.api.err(e))),
        }
    }

    fn flush(&mut self) {
        // SAFETY: valid opened context; drops buffered frames and reference state (the decoder is reusable afterwards).
        unsafe { (self.api.avcodec_flush_buffers)(self.ctx) };
    }
}

impl Drop for Dec {
    fn drop(&mut self) {
        // SAFETY: frees the context (and its own hardware device reference) and then our reference, each exactly once.
        unsafe {
            (self.api.avcodec_free_context)(&mut self.ctx);
            if !self.hwdev.is_null() {
                (self.api.av_buffer_unref)(&mut self.hwdev);
            }
        }
    }
}

/// Creates the D3D11VA hardware device context around the APPLICATION's device (so decoded textures can be used by the presenter without copies).
fn hw_device(api: &Arc<Api>, gpu: &Gpu) -> Result<Ptr, String> {
    // SAFETY: allocates a device context of type D3D11VA (an AVBufferRef whose `data` is an AVHWDeviceContext).
    let buf = unsafe { (api.av_hwdevice_ctx_alloc)(ffi::HWDEVICE_D3D11VA) };
    if buf.is_null() {
        return Err("av_hwdevice_ctx_alloc(D3D11VA) failed".into());
    }
    let mut buf_owned = buf;
    // SAFETY: `buf` is a fresh AVBufferRef: `data` (offset 8) points to the AVHWDeviceContext, whose `hwctx` (offset 16) points to the
    // AVD3D11VADeviceContext we may fill before `av_hwdevice_ctx_init`. The device gets one extra reference: FFmpeg releases the device it was given
    // when the context is freed.
    unsafe {
        let devctx: *mut u8 = rd(buf.cast(), 8);
        let hwctx: *mut u8 = rd(devctx, off::HWDEV_HWCTX);
        let raw = gpu.device.as_raw();
        std::mem::forget(gpu.device.clone());
        wr::<Ptr>(hwctx, off::D3D11DEV_DEVICE, raw);
        wr::<u32>(hwctx, off::D3D11DEV_BIND_FLAGS, D3D11_BIND_SHADER_RESOURCE);
    }
    // SAFETY: fully filled device context.
    let r = unsafe { (api.av_hwdevice_ctx_init)(buf) };
    if r < 0 {
        // SAFETY: releases the failed context.
        unsafe { (api.av_buffer_unref)(&mut buf_owned) };
        return Err(format!("av_hwdevice_ctx_init(D3D11VA): {}", api.err(r)));
    }
    Ok(buf)
}

fn probe_streams(api: &Arc<Api>, fmt: &Fmt) -> ClipProbe {
    let mut video = None;
    let mut audio = Vec::new();
    for i in 0..fmt.nb_streams() {
        let st = fmt.stream(i);
        // SAFETY: `st` is a valid AVStream of the open context; `par` its codec parameters; the metadata dictionary is owned by the stream.
        let (par, id, ty, tb_meta, avg, rfr) = unsafe {
            let par: Ptr = rd(st.cast(), off::STREAM_CODECPAR);
            let id: i32 = rd(st.cast(), off::STREAM_ID);
            let ty: c_int = rd(par.cast(), off::PAR_CODEC_TYPE);
            let meta: Ptr = rd(st.cast(), off::STREAM_METADATA);
            let avg: [i32; 2] = rd(st.cast(), off::STREAM_AVG_FRAME_RATE);
            let rfr: [i32; 2] = rd(st.cast(), off::STREAM_R_FRAME_RATE);
            (par, id, ty, meta, avg, rfr)
        };
        // SAFETY: valid codec parameters.
        let (cid, w, h, rate, ch) = unsafe {
            (
                rd::<c_int>(par.cast(), off::PAR_CODEC_ID),
                rd::<i32>(par.cast(), off::PAR_WIDTH),
                rd::<i32>(par.cast(), off::PAR_HEIGHT),
                rd::<i32>(par.cast(), off::PAR_SAMPLE_RATE),
                rd::<i32>(par.cast(), off::PAR_CH_NB),
            )
        };
        if ty == ffi::MEDIA_VIDEO && video.is_none() {
            let f = if avg[1] > 0 && avg[0] > 0 { avg } else { rfr };
            video = Some(VideoProbe {
                stream: i as i32,
                size: (w.max(0) as u32, h.max(0) as u32),
                fps: (f[0].max(0) as u32, f[1].max(0) as u32),
                codec: api.codec_name(cid),
                codec_id: cid,
            });
        } else if ty == ffi::MEDIA_AUDIO {
            let generic = |s: &str| {
                matches!(
                    s.trim().to_ascii_lowercase().as_str(),
                    "" | "soundhandler" | "audiohandler" | "videohandler" | "core media audio"
                )
            };
            let name = api
                .dict_get(tb_meta, "title")
                .filter(|s| !generic(s))
                .or_else(|| {
                    api.dict_get(tb_meta, "handler_name")
                        .filter(|s| !generic(s))
                });
            let language = api.dict_get(tb_meta, "language").filter(|s| s != "und");
            audio.push(AudioProbe {
                stream: i as i32,
                ordinal: audio.len(),
                id: id.max(0) as u64,
                codec: api.codec_name(cid),
                channels: ch.max(0) as u32,
                rate: rate.max(0) as u32,
                name,
                language,
                start: None,
            });
        }
    }
    ClipProbe {
        duration: fmt.duration_hns(),
        start: fmt.start_hns(),
        video,
        audio,
    }
}

/// Packets read at most while looking for the first packet of every audio track (a track that starts late in an interleaved file still shows up
/// within the first seconds).
const START_SCAN_PACKETS: usize = 4096;

/// Reads the first packet of every audio track (bounded) to learn where each track starts on the container timeline.
fn fill_audio_starts(api: &Arc<Api>, fmt: &Fmt, probe: &mut ClipProbe) {
    if probe.audio.is_empty() {
        return;
    }
    let Ok(pkt) = Pkt::new(api) else { return };
    for _ in 0..START_SCAN_PACKETS {
        if probe.audio.iter().all(|a| a.start.is_some()) {
            break;
        }
        // SAFETY: live context and an empty reusable packet.
        let r = unsafe { (api.av_read_frame)(fmt.p, pkt.p) };
        if r < 0 {
            break;
        }
        // SAFETY: packet just filled by av_read_frame; plain field reads at verified offsets.
        let (si, pts, dts) = unsafe {
            (
                rd::<c_int>(pkt.p.cast(), off::PKT_STREAM_INDEX),
                rd::<i64>(pkt.p.cast(), off::PKT_PTS),
                rd::<i64>(pkt.p.cast(), off::PKT_DTS),
            )
        };
        // SAFETY: releases the packet's data.
        unsafe { (api.av_packet_unref)(pkt.p) };
        if let Some(a) = probe
            .audio
            .iter_mut()
            .find(|a| a.stream == si && a.start.is_none())
        {
            let ts = if pts != NOPTS { pts } else { dts };
            if ts != NOPTS {
                // SAFETY: `stream(si)` is valid for a stream index the probe reported.
                let tb: [i32; 2] =
                    unsafe { rd(fmt.stream(si as usize).cast(), off::STREAM_TIME_BASE) };
                a.start = Some(to_hns(ts, tb[0], tb[1]));
            }
        }
    }
}

/// Process-wide cache of the loaded libraries, per folder. MEASURED (Task 012): loading and unloading the four FFmpeg DLLs leaks about 34 kernel handles per
/// load/unload cycle even when nothing is decoded (the libraries' own initialisation, not this crate), so the libraries are loaded ONCE per folder and
/// stay loaded for the life of the process: the cost is bounded (one load) instead of growing with every clip opened. A failed load is not cached.
fn cached_api(dir: &Path) -> Result<Arc<Api>, String> {
    static CACHE: Mutex<Vec<(PathBuf, Arc<Api>)>> = Mutex::new(Vec::new());
    // the key is the canonical folder, so two spellings of one folder share one load
    let dir = &ffi::canonical_dll_dir(dir)?;
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, api)) = cache.iter().find(|(d, _)| d == dir) {
        return Ok(Arc::clone(api));
    }
    let api = Api::load(dir)?;
    cache.push((dir.to_path_buf(), Arc::clone(&api)));
    Ok(api)
}

impl Ffmpeg {
    /// Loads the libraries from `opts.dir` (ABI and licence are verified, see `ffi::Api::load`).
    pub fn load(opts: &FfmpegOptions) -> Result<Self, String> {
        Ok(Ffmpeg {
            api: cached_api(&opts.dir)?,
            hw: opts.hw,
        })
    }

    /// Reads the facts of a clip (demuxer only; nothing is decoded).
    pub fn probe(&self, path: &str) -> Result<ClipProbe, String> {
        let fmt = Fmt::open(&self.api, path)?;
        let mut p = probe_streams(&self.api, &fmt);
        fill_audio_starts(&self.api, &fmt, &mut p);
        Ok(p)
    }

    /// Opens the video decoder (hardware when the policy allows) on the application's device.
    pub fn open_video(&self, path: &str, gpu: &Gpu, probe: &VideoProbe) -> Result<FfVideo, String> {
        let t0 = Instant::now();
        let fmt = Fmt::open(&self.api, path)?;
        let st = fmt.stream(probe.stream as usize);
        let want_hw = self.hw != HwMode::Software;
        let dec = Dec::open(&self.api, st, want_hw.then_some(gpu))?;
        // SAFETY: valid stream of the open context.
        let tb: [i32; 2] = unsafe { rd(st.cast(), off::STREAM_TIME_BASE) };
        let pkt = Pkt::new(&self.api)?;
        Ok(FfVideo {
            api: Arc::clone(&self.api),
            fmt,
            dec,
            pkt,
            stream: probe.stream,
            tb: (tb[0], tb[1]),
            hw: self.hw,
            eof_sent: false,
            gpu_frames: 0,
            sys_frames: 0,
            codec: probe.codec.clone(),
            open_ms: t0.elapsed().as_secs_f64() * 1e3,
        })
    }

    /// Opens the audio decoder of one stream (its own demuxer, other streams discarded).
    pub fn open_audio(&self, path: &str, probe: &AudioProbe) -> Result<FfAudio, String> {
        let fmt = Fmt::open(&self.api, path)?;
        for i in 0..fmt.nb_streams() {
            if i as i32 != probe.stream {
                // SAFETY: valid stream pointer; `discard` is a plain int field of the supported ABI (AVDISCARD_ALL = the demuxer drops its packets).
                unsafe { wr::<c_int>(fmt.stream(i).cast(), off::STREAM_DISCARD, ffi::DISCARD_ALL) };
            }
        }
        let st = fmt.stream(probe.stream as usize);
        let dec = Dec::open(&self.api, st, None)?;
        // SAFETY: valid stream of the open context.
        let tb: [i32; 2] = unsafe { rd(st.cast(), off::STREAM_TIME_BASE) };
        Ok(FfAudio {
            api: Arc::clone(&self.api),
            fmt,
            dec,
            pkt: Pkt::new(&self.api)?,
            stream: probe.stream,
            tb: (tb[0], tb[1]),
            eof_sent: false,
            swr: None,
            next_ts: None,
        })
    }
}

/// Video decoder as a `FrameSource`.
#[derive(Debug)]
pub struct FfVideo {
    api: Arc<Api>,
    fmt: Fmt,
    dec: Dec,
    pkt: Pkt,
    stream: i32,
    tb: (i32, i32),
    hw: HwMode,
    eof_sent: bool,
    gpu_frames: u64,
    sys_frames: u64,
    codec: String,
    open_ms: f64,
}

impl FfVideo {
    /// Evidence for the report: what the decoder really did.
    pub fn evidence(&self) -> HwEvidence {
        HwEvidence {
            decoder_name: format!(
                "FFmpeg {} ({})",
                self.codec,
                match (self.gpu_frames, self.sys_frames) {
                    (0, 0) => "no frame yet",
                    (_, 0) => "D3D11VA hardware",
                    (0, _) => "software",
                    _ => "mixed",
                }
            ),
            d3d11_aware: self.hw != HwMode::Software,
            gpu_frames: self.gpu_frames,
            system_memory_frames: self.sys_frames,
            output_subtype: String::new(),
        }
    }

    /// Time to open the container and the decoder (ms).
    pub fn open_ms(&self) -> f64 {
        self.open_ms
    }

    fn frame_to_vframe(&mut self, f: AvFrame) -> Result<VFrame, String> {
        // SAFETY: `f.p` is a decoded frame of the supported ABI (fields written by the decoder).
        let (pts, best, format, d0, d1) = unsafe {
            (
                rd::<i64>(f.p.cast(), off::FRAME_PTS),
                rd::<i64>(f.p.cast(), off::FRAME_BEST_EFFORT),
                rd::<c_int>(f.p.cast(), off::FRAME_FORMAT),
                rd::<Ptr>(f.p.cast(), off::FRAME_DATA),
                rd::<usize>(f.p.cast(), off::FRAME_DATA + 8),
            )
        };
        let raw = if pts == NOPTS { best } else { pts };
        let ts = if raw == NOPTS {
            0
        } else {
            to_hns(raw, self.tb.0, self.tb.1)
        };
        let tex = if format == ffi::PIX_D3D11 && !d0.is_null() {
            // SAFETY: for AV_PIX_FMT_D3D11 `data[0]` is an `ID3D11Texture2D*` (texture array) and `data[1]` the array slice index; the texture stays
            // alive while the frame (our owner) holds its pool reference; `from_raw_borrowed` + `cloned` takes an additional COM reference.
            unsafe {
                ID3D11Texture2D::from_raw_borrowed(&d0)
                    .cloned()
                    .map(|t| (t, d1 as u32))
            }
        } else {
            None
        };
        if tex.is_some() {
            self.gpu_frames += 1;
        } else {
            if self.hw == HwMode::Required {
                return Err(
                    "hardware decode required but the decoder delivered a software frame".into(),
                );
            }
            self.sys_frames += 1;
        }
        Ok(VFrame::new(ts, tex, FrameOwner::new(f)))
    }
}

impl FrameSource for FfVideo {
    fn seek(&mut self, t: i64) -> Result<(), String> {
        let ts = ffi::from_hns(t, self.tb.0, self.tb.1);
        self.fmt.seek(self.stream, ts)?;
        self.dec.flush();
        self.eof_sent = false;
        Ok(())
    }

    fn read_next(&mut self) -> Result<Option<VFrame>, String> {
        loop {
            match self.dec.receive()? {
                Recv::Frame(f) => return self.frame_to_vframe(f).map(Some),
                Recv::Eof => return Ok(None),
                Recv::Again => {}
            }
            if self.eof_sent {
                return Ok(None);
            }
            // SAFETY: live context and packet; on success the packet owns data until `av_packet_unref`.
            let r = unsafe { (self.api.av_read_frame)(self.fmt.p, self.pkt.p) };
            if r == ffi::AVERROR_EOF {
                self.dec.send(std::ptr::null_mut())?;
                self.eof_sent = true;
                continue;
            }
            if r < 0 {
                return Err(format!("av_read_frame: {}", self.api.err(r)));
            }
            // SAFETY: the packet was just filled by `av_read_frame`.
            let idx: c_int = unsafe { rd(self.pkt.p.cast(), off::PKT_STREAM_INDEX) };
            if idx == self.stream {
                self.dec.send(self.pkt.p)?;
            }
            // SAFETY: releases the packet's data (the decoder keeps its own reference).
            unsafe { (self.api.av_packet_unref)(self.pkt.p) };
        }
    }

    fn counters(&self) -> (u64, u64) {
        (self.gpu_frames, self.sys_frames)
    }
}

// SAFETY: `FfVideo` is owned and used by exactly one decode thread (see `FrameSource`); FFmpeg objects have no thread affinity.
unsafe impl Send for FfVideo {}

/// Sample-rate/format converter (swresample) to the mixer's fixed format: interleaved stereo f32 at 48 kHz.
#[derive(Debug)]
struct Swr {
    api: Arc<Api>,
    p: Ptr,
    key: (c_int, c_int, c_int),
}

impl Drop for Swr {
    fn drop(&mut self) {
        // SAFETY: frees the converter exactly once.
        unsafe { (self.api.swr_free)(&mut self.p) };
    }
}

/// Audio decoder of one stream as a `player::TrackSource`.
#[derive(Debug)]
pub struct FfAudio {
    api: Arc<Api>,
    fmt: Fmt,
    dec: Dec,
    pkt: Pkt,
    stream: i32,
    tb: (i32, i32),
    eof_sent: bool,
    swr: Option<Swr>,
    next_ts: Option<i64>,
}

// SAFETY: owned and used by one decode thread of the engine at a time; FFmpeg objects have no thread affinity.
unsafe impl Send for FfAudio {}

impl FfAudio {
    fn converter(&mut self, frame: &AvFrame) -> Result<Ptr, String> {
        // SAFETY: decoded audio frame of the supported ABI.
        let (fmt, rate, ch) = unsafe {
            (
                rd::<c_int>(frame.p.cast(), off::FRAME_FORMAT),
                rd::<c_int>(frame.p.cast(), off::FRAME_SAMPLE_RATE),
                rd::<c_int>(frame.p.cast(), off::FRAME_CH_LAYOUT + 4),
            )
        };
        let key = (fmt, rate, ch);
        if self.swr.as_ref().is_some_and(|s| s.key == key) {
            return Ok(self.swr.as_ref().map_or(std::ptr::null_mut(), |s| s.p));
        }
        self.swr = None;
        let mut out_layout = [0u8; off::CH_LAYOUT_SIZE];
        let mut p: Ptr = std::ptr::null_mut();
        // SAFETY: `out_layout` is a zeroed AVChannelLayout-sized buffer initialised by `av_channel_layout_default` (stereo) and released by
        // `av_channel_layout_uninit`; the input layout is the frame's own; `swr_alloc_set_opts2` copies both layouts; on failure `p` stays null.
        let r = unsafe {
            (self.api.av_channel_layout_default)(out_layout.as_mut_ptr().cast(), 2);
            let r = (self.api.swr_alloc_set_opts2)(
                &mut p,
                out_layout.as_mut_ptr().cast(),
                ffi::SAMPLE_FLT,
                OUT_RATE,
                frame.p.cast::<u8>().add(off::FRAME_CH_LAYOUT).cast(),
                fmt,
                rate,
                0,
                std::ptr::null_mut(),
            );
            (self.api.av_channel_layout_uninit)(out_layout.as_mut_ptr().cast());
            r
        };
        if r < 0 || p.is_null() {
            return Err(format!("swr_alloc_set_opts2: {}", self.api.err(r)));
        }
        let s = Swr {
            api: Arc::clone(&self.api),
            p,
            key,
        };
        // SAFETY: configured converter.
        let r = unsafe { (self.api.swr_init)(p) };
        if r < 0 {
            return Err(format!("swr_init: {}", self.api.err(r)));
        }
        self.swr = Some(s);
        Ok(p)
    }

    fn convert(&mut self, frame: &AvFrame) -> Result<AudioBlock, String> {
        let swr = self.converter(frame)?;
        // SAFETY: decoded audio frame of the supported ABI.
        let (n, rate, pts, ext) = unsafe {
            (
                rd::<c_int>(frame.p.cast(), off::FRAME_NB_SAMPLES),
                rd::<c_int>(frame.p.cast(), off::FRAME_SAMPLE_RATE).max(1),
                rd::<i64>(frame.p.cast(), off::FRAME_PTS),
                rd::<*const *const u8>(frame.p.cast(), off::FRAME_EXTENDED_DATA),
            )
        };
        let cap = (i64::from(n) * i64::from(OUT_RATE) / i64::from(rate) + 256) as usize;
        let mut out = vec![0f32; cap * 2];
        let mut outp = out.as_mut_ptr().cast::<u8>();
        // SAFETY: `outp` has room for `cap` stereo f32 frames (`cap * 2` floats); `ext` is the frame's array of plane pointers holding `n` samples
        // per channel; the converter matches the frame's format (key checked in `converter`).
        let got = unsafe { (self.api.swr_convert)(swr, &mut outp, cap as c_int, ext, n) };
        if got < 0 {
            return Err(format!("swr_convert: {}", self.api.err(got)));
        }
        out.truncate(got as usize * 2);
        let ts = if pts == NOPTS {
            self.next_ts.unwrap_or(0)
        } else {
            to_hns(pts, self.tb.0, self.tb.1)
        };
        self.next_ts = Some(ts + i64::from(got) * 10_000_000 / i64::from(OUT_RATE));
        Ok(AudioBlock { ts, data: out })
    }
}

impl TrackSource for FfAudio {
    fn seek(&mut self, t: i64) -> Result<(), String> {
        let ts = ffi::from_hns(t, self.tb.0, self.tb.1);
        self.fmt.seek(self.stream, ts)?;
        self.dec.flush();
        self.eof_sent = false;
        self.swr = None;
        self.next_ts = None;
        Ok(())
    }

    fn read(&mut self) -> Result<Option<AudioBlock>, String> {
        loop {
            match self.dec.receive()? {
                Recv::Frame(f) => return self.convert(&f).map(Some),
                Recv::Eof => return Ok(None),
                Recv::Again => {}
            }
            if self.eof_sent {
                return Ok(None);
            }
            // SAFETY: live context and packet.
            let r = unsafe { (self.api.av_read_frame)(self.fmt.p, self.pkt.p) };
            if r == ffi::AVERROR_EOF {
                self.dec.send(std::ptr::null_mut())?;
                self.eof_sent = true;
                continue;
            }
            if r < 0 {
                return Err(format!("av_read_frame: {}", self.api.err(r)));
            }
            // SAFETY: the packet was just filled by `av_read_frame`.
            let idx: c_int = unsafe { rd(self.pkt.p.cast(), off::PKT_STREAM_INDEX) };
            if idx == self.stream {
                self.dec.send(self.pkt.p)?;
            }
            // SAFETY: releases the packet's data.
            unsafe { (self.api.av_packet_unref)(self.pkt.p) };
        }
    }
}

/// Convenience: path of the default FFmpeg folder inside a checkout (`tools/ffmpeg-lgpl/...`), found by searching for `avcodec-62.dll`.
pub fn find_local_ffmpeg(repo: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: u32) -> Option<PathBuf> {
        if dir.join("avcodec-62.dll").is_file() {
            return Some(dir.to_path_buf());
        }
        if depth == 0 {
            return None;
        }
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .filter(|e| e.path().is_dir())
            .find_map(|e| walk(&e.path(), depth - 1))
    }
    walk(&repo.join("tools").join("ffmpeg-lgpl"), 4)
}
