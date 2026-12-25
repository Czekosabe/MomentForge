//! Media Foundation Source Reader layer (demux + decode) of the playback PoC. EXPERIMENTAL.
//!
//! * `inspect` — opens a file WITHOUT decoding and lists its streams (what the demuxer/native types report).
//! * `VideoSource` — video stream decoded to NV12; the decoder is given the D3D11 device manager so that a DXVA decoder delivers GPU textures
//!   (`IMFDXGIBuffer`). Evidence of what really happened is kept: the decoder MFT name, whether samples were GPU textures, and counters of
//!   software (system-memory) frames. Opening a file is NOT treated as proof of hardware decoding.
//! * `AudioSource` — ONE audio stream (one Source Reader per track, so a track that is not read can never fill an unbounded internal queue),
//!   converted to interleaved `f32` stereo 48 kHz by the reader.

#![allow(unsafe_code)] // COM calls of Media Foundation / D3D11; SAFETY comments below (docs/UNSAFE_INVENTORY.md)

use std::time::Instant;

use windows::Win32::Foundation::{E_POINTER, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIAdapter1, IDXGIDevice};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFDXGIBuffer, IMFDXGIDeviceManager, IMFMediaSource, IMFMediaType, IMFSample,
    IMFSourceReader, IMFSourceReaderEx, MF_ACCESSMODE_READ, MF_BYTESTREAM_CONTENT_TYPE,
    MF_E_INVALIDSTREAMNUMBER, MF_FILEFLAGS_ALLOW_WRITE_SHARING, MF_MT_ALL_SAMPLES_INDEPENDENT,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_OBJECT_TYPE, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_PD_DURATION,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_RESOLUTION_MEDIASOURCE, MF_SA_D3D11_AWARE,
    MF_SOURCE_READER_D3D_MANAGER, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION, MFAudioFormat_Float,
    MFCreateAttributes, MFCreateDXGIDeviceManager, MFCreateFile, MFCreateMediaType,
    MFCreateSourceReaderFromMediaSource, MFCreateSourceResolver, MFMediaType_Audio,
    MFMediaType_Video, MFStartup, MFT_FRIENDLY_NAME_Attribute, MFVideoFormat_NV12,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Variant::{VT_I8, VT_UI8};
use windows::core::{GUID, IUnknown, Interface, PCWSTR, PWSTR, w};

use crate::container::Container;

/// `MF_SOURCE_READER_FIRST_VIDEO_STREAM` and friends (numeric values of the documented constants).
const FIRST_VIDEO: u32 = 0xFFFF_FFFC;
const ALL_STREAMS: u32 = 0xFFFF_FFFE;
const MEDIASOURCE: u32 = 0xFFFF_FFFF;

fn err(what: &str, e: &windows::core::Error) -> String {
    format!("{what}: {e}")
}

/// Starts COM (MTA) and Media Foundation once per process.
pub fn startup() -> Result<(), String> {
    use std::sync::OnceLock;
    static R: OnceLock<Result<(), String>> = OnceLock::new();
    R.get_or_init(|| {
        // SAFETY: plain calls; MF_VERSION is the constant of the linked headers.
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

fn pv_i64(v: i64) -> PROPVARIANT {
    PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_I8,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 { hVal: v },
            }),
        },
    }
}

/// Unsigned 64-bit value of a `VT_UI8` PROPVARIANT (the presentation duration), `None` for other types.
fn pv_u64(pv: &PROPVARIANT) -> Option<u64> {
    // SAFETY: the union member is read only after the type tag says it is a 64-bit unsigned integer.
    unsafe {
        let inner = &pv.Anonymous.Anonymous;
        (inner.vt == VT_UI8).then_some(inner.Anonymous.uhVal)
    }
}

/// `MF_MT_FRAME_SIZE` / `MF_MT_FRAME_RATE` style attribute: two 32-bit values packed into one UINT64 (high, low).
fn pair(mt: &IMFMediaType, key: &GUID) -> (u32, u32) {
    // SAFETY: valid media type.
    let v = unsafe { mt.GetUINT64(key) }.unwrap_or(0);
    ((v >> 32) as u32, v as u32)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A D3D11 device + DXGI device manager for hardware decoding.
#[derive(Debug, Clone)]
pub struct Gpu {
    /// Device.
    pub device: ID3D11Device,
    /// Immediate context (protected for multi-threaded use).
    pub ctx: ID3D11DeviceContext,
    /// Manager handed to the Source Reader.
    pub manager: IMFDXGIDeviceManager,
    /// Adapter name and LUID text (for the report).
    pub adapter: String,
    _live: crate::live::Guard,
}

impl Gpu {
    /// Creates the device on the adapter with `luid` (LUID text as printed by `mf-capture inventory`) or on the default adapter.
    pub fn new(luid: Option<&str>) -> Result<Self, String> {
        startup()?;
        let adapter1 =
            capture_poc::gpuinfo::find_adapter(luid).map_err(|e| format!("adapter: {e}"))?;
        // SAFETY: valid adapter interface.
        let desc = unsafe { adapter1.GetDesc1() }.map_err(|e| err("GetDesc1", &e))?;
        let name = format!(
            "{} ({})",
            String::from_utf16_lossy(&desc.Description).trim_end_matches('\0'),
            capture_poc::gpuinfo::luid_text(desc.AdapterLuid)
        );
        let base: IDXGIAdapter = adapter1.cast().map_err(|e| err("IDXGIAdapter", &e))?;
        let (mut device, mut ctx) = (None, None);
        // SAFETY: valid out-pointers (live locals); with an explicit adapter the driver type must be UNKNOWN (documented).
        unsafe {
            D3D11CreateDevice(
                Some(&base),
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )
        }
        .map_err(|e| err("D3D11CreateDevice", &e))?;
        let device = device.ok_or("no device")?;
        let ctx = ctx.ok_or("no context")?;
        if let Ok(mt) = device.cast::<ID3D10Multithread>() {
            // SAFETY: valid interface; only toggles an internal lock (the decoder uses the device from its own threads).
            let _ = unsafe { mt.SetMultithreadProtected(true) };
        }
        let mut token = 0u32;
        let mut mgr: Option<IMFDXGIDeviceManager> = None;
        // SAFETY: valid out-pointers.
        unsafe { MFCreateDXGIDeviceManager(&mut token, &mut mgr) }
            .map_err(|e| err("MFCreateDXGIDeviceManager", &e))?;
        let manager = mgr.ok_or("no device manager")?;
        // SAFETY: valid manager/device/token.
        unsafe { manager.ResetDevice(&device, token) }.map_err(|e| err("ResetDevice", &e))?;
        Ok(Self {
            device,
            ctx,
            manager,
            adapter: name,
            _live: crate::live::Guard::new(&crate::live::GPU_HANDLES),
        })
    }
}

impl Gpu {
    /// The adapter this device was created on (for GPU memory queries).
    pub fn dxgi_adapter(&self) -> Option<IDXGIAdapter1> {
        let dxgi: IDXGIDevice = self.device.cast().ok()?;
        // SAFETY: valid DXGI device; `GetAdapter` returns an owned reference.
        let a = unsafe { dxgi.GetAdapter() }.ok()?;
        a.cast().ok()
    }

    /// `Flush` of the immediate context: the point at which Direct3D 11 actually frees resources that were released before (see `VideoPlayer::close`).
    pub fn flush(&self) {
        // SAFETY: valid immediate context; the call only submits queued work and processes deferred destruction.
        unsafe { self.ctx.Flush() };
    }

    /// Releases deferred destruction of D3D11 objects: `ClearState` + `Flush` on the immediate context (diagnostic for the lifecycle test).
    pub fn flush_and_clear(&self) {
        // SAFETY: valid immediate context; both calls only submit/clear state.
        unsafe {
            self.ctx.ClearState();
            self.ctx.Flush();
        }
    }
}

/// Kind of a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Video.
    Video,
    /// Audio.
    Audio,
    /// Anything else (subtitles, data).
    Other,
}

/// One stream of a file as reported by the demuxer.
#[derive(Debug, Clone)]
pub struct StreamInfo {
    /// Source Reader stream index.
    pub index: u32,
    /// Kind.
    pub kind: Kind,
    /// Subtype GUID as FourCC / format tag text.
    pub subtype: String,
    /// Video size.
    pub size: (u32, u32),
    /// Video frame rate (num, den).
    pub fps: (u32, u32),
    /// Audio channels / sample rate.
    pub audio: (u32, u32),
}

/// Result of `inspect`.
#[derive(Debug, Clone)]
pub struct FileInfo {
    /// Duration in 100 ns units (0 = unknown).
    pub duration: i64,
    /// Streams in demuxer order.
    pub streams: Vec<StreamInfo>,
    /// Time to open and enumerate (ms).
    pub open_ms: f64,
}

fn subtype_text(g: &GUID) -> String {
    // Media Foundation base GUID {XXXXXXXX-0000-0010-8000-00AA00389B71}: Data1 is a FourCC (video) or a format tag (audio)
    let is_base =
        g.data2 == 0 && g.data3 == 0x0010 && g.data4 == [0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];
    if !is_base {
        return format!("{g:?}");
    }
    let b = g.data1.to_le_bytes();
    if b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b' ') {
        String::from_utf8_lossy(&b).trim().to_string()
    } else {
        format!("tag 0x{:04X}", g.data1)
    }
}

/// Opens a plain Source Reader (no D3D manager) for the read-only attribute probe (`mfprobe`).
pub(crate) fn open_reader_for_probe(path: &str) -> Result<IMFSourceReader, String> {
    open_reader(path, None)
}

fn open_reader(path: &str, attrs: Option<&IMFAttributes>) -> Result<IMFSourceReader, String> {
    // files that are obviously not a usable container never reach Media Foundation (L-41); the check also says which container it is
    let kind = crate::container::quick_check(std::path::Path::new(path))
        .map_err(|e| format!("open '{path}': {e}"))?;
    startup()?;
    let source = open_media_source(path, kind).map_err(|e| err(&format!("open '{path}'"), &e))?;
    // SAFETY: valid media source; `attrs` is a valid interface or None. The reader shuts the source down when it is released (documented default).
    unsafe { MFCreateSourceReaderFromMediaSource(&source, attrs) }.map_err(|e| {
        // SAFETY: valid media source that no reader took over.
        let _ = unsafe { source.Shutdown() };
        err(&format!("open '{path}'"), &e)
    })
}

/// Opens the media source with the ONE system module for the container that the header check found (L-381).
///
/// `MFCreateSourceReaderFromURL` tries every other installed module when the one for the file refuses it, and every MP4 that Media Foundation refused cost
/// the process 4 handles for good (2 of them events of the system Matroska module). Here the content type is stated and the resolver may not try the
/// others. The file name plays no part: an MP4 named `.avi` still opens. As before, a file that another program holds open for writing opens as well.
fn open_media_source(path: &str, kind: Container) -> windows::core::Result<IMFMediaSource> {
    let mime = match kind {
        Container::Mp4 => w!("video/mp4"),
        Container::Mkv => w!("video/x-matroska"),
    };
    let name = wide(path);
    let mut object: Option<IUnknown> = None;
    let mut object_type = MF_OBJECT_TYPE::default();
    // SAFETY: NUL-terminated wide strings that outlive the calls, valid interfaces, live out-pointers. The byte stream is closed here when no source
    // took it over; otherwise the source holds the last reference to it.
    unsafe {
        let stream = MFCreateFile(
            MF_ACCESSMODE_READ,
            MF_OPENMODE_FAIL_IF_NOT_EXIST,
            MF_FILEFLAGS_ALLOW_WRITE_SHARING,
            PCWSTR(name.as_ptr()),
        )?;
        let made = stream
            .cast::<IMFAttributes>()
            .and_then(|a| a.SetString(&MF_BYTESTREAM_CONTENT_TYPE, mime))
            .and_then(|()| MFCreateSourceResolver())
            .and_then(|r| {
                r.CreateObjectFromByteStream(
                    &stream,
                    None,
                    MF_RESOLUTION_MEDIASOURCE.0 as u32,
                    None,
                    &mut object_type,
                    &mut object,
                )
            })
            .and_then(|()| object.ok_or(windows::core::Error::from(E_POINTER)))
            .and_then(|o| o.cast::<IMFMediaSource>());
        if made.is_err() {
            let _ = stream.Close();
        }
        made
    }
}

fn native_info(index: u32, mt: &IMFMediaType) -> StreamInfo {
    // SAFETY: valid media type; out-pointers are live locals.
    unsafe {
        let major = mt.GetGUID(&MF_MT_MAJOR_TYPE).unwrap_or_default();
        let sub = mt
            .GetGUID(&MF_MT_SUBTYPE)
            .map(|g| subtype_text(&g))
            .unwrap_or_else(|_| "?".into());
        let kind = if major == MFMediaType_Video {
            Kind::Video
        } else if major == MFMediaType_Audio {
            Kind::Audio
        } else {
            Kind::Other
        };
        let (mut w, mut h, mut n, mut d) = (0u32, 0u32, 0u32, 0u32);
        let _ = (&mut w, &mut h, &mut n, &mut d);
        if kind == Kind::Video {
            (w, h) = pair(mt, &MF_MT_FRAME_SIZE);
            (n, d) = pair(mt, &MF_MT_FRAME_RATE);
        }
        let (ch, rate) = if kind == Kind::Audio {
            (
                mt.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(0),
                mt.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(0),
            )
        } else {
            (0, 0)
        };
        StreamInfo {
            index,
            kind,
            subtype: sub,
            size: (w, h),
            fps: (n, d),
            audio: (ch, rate),
        }
    }
}

/// Opens `path` and lists its streams; does not decode. A file the container layer cannot open returns the system error text.
pub fn inspect(path: &str) -> Result<FileInfo, String> {
    let t0 = Instant::now();
    let reader = open_reader(path, None)?;
    let mut streams = Vec::new();
    for idx in 0..64u32 {
        // SAFETY: valid reader; index beyond the last stream returns MF_E_INVALIDSTREAMNUMBER.
        match unsafe { reader.GetNativeMediaType(idx, 0) } {
            Ok(mt) => streams.push(native_info(idx, &mt)),
            Err(e) if e.code() == MF_E_INVALIDSTREAMNUMBER => break,
            Err(e) => return Err(err(&format!("stream {idx}"), &e)),
        }
    }
    // SAFETY: valid reader; the returned PROPVARIANT is converted and dropped here.
    let duration = unsafe { reader.GetPresentationAttribute(MEDIASOURCE, &MF_PD_DURATION) }
        .ok()
        .and_then(|pv| pv_u64(&pv))
        .unwrap_or(0) as i64;
    Ok(FileInfo {
        duration,
        streams,
        open_ms: t0.elapsed().as_secs_f64() * 1e3,
    })
}

/// What the video decode path really did (the PoC does not assume hardware decoding).
#[derive(Debug, Clone, Default)]
pub struct HwEvidence {
    /// Friendly name of the decoder MFT chosen by the Source Reader.
    pub decoder_name: String,
    /// The decoder declares Direct3D 11 awareness (`MF_SA_D3D11_AWARE`).
    pub d3d11_aware: bool,
    /// Frames delivered as GPU textures (`IMFDXGIBuffer`).
    pub gpu_frames: u64,
    /// Frames delivered in system memory (software / copy path) — an explicit fallback marker.
    pub system_memory_frames: u64,
    /// Output subtype actually negotiated (NV12 requested).
    pub output_subtype: String,
}

// SAFETY (each of the three impls below): Media Foundation source readers and samples are free-threaded COM objects used by ONE thread at a time
// (the decode thread owns the reader; a frame is moved to the presenter thread and not touched by the decoder afterwards); the D3D11 device is
// created multithread-protected. The raw pointers inside the `windows` interface wrappers are what makes them `!Send` by default.
// SAFETY: see the comment above (reader owned by exactly one decode thread).
unsafe impl Send for VideoSource {}
// SAFETY: see the comment above (reader owned by exactly one decode thread).
unsafe impl Send for AudioSource {}
// SAFETY: see the comment above (a frame is handed over to the presenter; the decoder does not touch it afterwards).
unsafe impl Send for VFrame {}

/// Whatever keeps the memory behind a frame valid (the backend's sample/frame reference); dropped together with the frame.
pub struct FrameOwner(#[allow(dead_code)] Box<dyn std::any::Any>);

impl std::fmt::Debug for FrameOwner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FrameOwner")
    }
}

impl FrameOwner {
    /// Wraps the backend object that must stay alive as long as the frame.
    pub fn new<T: 'static>(owner: T) -> Self {
        FrameOwner(Box::new(owner))
    }
}

// SAFETY: the owner is only dropped (never used) by whichever thread drops the frame; the backends' objects (COM samples, FFmpeg frame references)
// are released from any thread (free-threaded COM, reference-counted AVBuffer); see the comment on `VFrame`.
unsafe impl Send for FrameOwner {}

/// A source of decoded video frames in presentation order: Media Foundation (`VideoSource`) or an alternative backend (FFmpeg, Task 012).
/// The decode thread of the player owns it; it is never used from two threads at once.
pub trait FrameSource: Send {
    /// Repositions to the nearest random-access point at or before `t` (100 ns); the player's selector advances to the requested frame.
    fn seek(&mut self, t: i64) -> Result<(), String>;
    /// Next frame in presentation order; `Ok(None)` at the end of the stream.
    fn read_next(&mut self) -> Result<Option<VFrame>, String>;
    /// (frames delivered as GPU textures, frames delivered in system memory) so far.
    fn counters(&self) -> (u64, u64);
}

impl FrameSource for VideoSource {
    fn seek(&mut self, t: i64) -> Result<(), String> {
        VideoSource::seek(self, t)
    }
    fn read_next(&mut self) -> Result<Option<VFrame>, String> {
        VideoSource::read_next(self)
    }
    fn counters(&self) -> (u64, u64) {
        (self.evidence.gpu_frames, self.evidence.system_memory_frames)
    }
}

impl VFrame {
    /// A frame of any backend: presentation time (100 ns), the GPU texture and array slice if the frame lives in a texture, and the owner keeping it valid.
    pub fn new(ts: i64, tex: Option<(ID3D11Texture2D, u32)>, owner: FrameOwner) -> Self {
        VFrame {
            ts,
            tex,
            _owner: owner,
            generation: 0,
            _live: crate::live::Guard::new(&crate::live::FRAMES),
        }
    }
}

/// One decoded video frame.
#[derive(Debug)]
pub struct VFrame {
    /// Presentation time, 100 ns.
    pub ts: i64,
    /// GPU texture and subresource (array slice) of the decoder output, if the sample is a DXGI buffer.
    pub tex: Option<(ID3D11Texture2D, u32)>,
    /// Keeps the decoder surface alive until the frame is dropped (an `IMFSample` for Media Foundation, an `AVFrame` reference for FFmpeg).
    pub _owner: FrameOwner,
    /// Seek/control generation the frame belongs to (set by the player).
    pub generation: u64,
    _live: crate::live::Guard,
}

/// Video stream decoded to NV12.
#[derive(Debug)]
pub struct VideoSource {
    reader: IMFSourceReader,
    /// Frame size.
    pub size: (u32, u32),
    /// Native frame rate.
    pub fps: (u32, u32),
    /// Native subtype text.
    pub codec: String,
    /// Evidence counters.
    pub evidence: HwEvidence,
    /// Time to open + negotiate (ms).
    pub open_ms: f64,
    _live: crate::live::Guard,
}

impl VideoSource {
    /// Opens the first video stream; `use_gpu = false` omits the D3D manager (forces a system-memory decode path; used to compare).
    pub fn open(path: &str, gpu: Option<&Gpu>) -> Result<Self, String> {
        let t0 = Instant::now();
        startup()?;
        let mut attrs: Option<IMFAttributes> = None;
        // SAFETY: valid out-pointer.
        unsafe { MFCreateAttributes(&mut attrs, 4) }.map_err(|e| err("MFCreateAttributes", &e))?;
        let attrs = attrs.ok_or("no attributes")?;
        if let Some(g) = gpu {
            // SAFETY: valid attribute store and manager (kept alive by the caller's `Gpu`).
            unsafe {
                attrs
                    .SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &g.manager)
                    .map_err(|e| err("SET D3D_MANAGER", &e))?;
                let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
            }
        }
        let reader = open_reader(path, Some(&attrs))?;
        // SAFETY: valid reader; selection and media types are plain calls.
        unsafe {
            reader
                .SetStreamSelection(ALL_STREAMS, false)
                .map_err(|e| err("deselect all", &e))?;
            reader
                .SetStreamSelection(FIRST_VIDEO, true)
                .map_err(|e| err("select video", &e))?;
        }
        // SAFETY: valid reader.
        let native = unsafe { reader.GetNativeMediaType(FIRST_VIDEO, 0) }
            .map_err(|e| err("no video stream", &e))?;
        let ni = native_info(FIRST_VIDEO, &native);
        // SAFETY: valid media type factory/out values.
        let want = unsafe { MFCreateMediaType() }.map_err(|e| err("MFCreateMediaType", &e))?;
        // SAFETY: valid media type; GUID constants.
        unsafe {
            want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| err("set major", &e))?;
            want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
                .map_err(|e| err("set NV12", &e))?;
            reader
                .SetCurrentMediaType(FIRST_VIDEO, None, &want)
                .map_err(|e| {
                    err(
                        "SetCurrentMediaType(NV12): the decoder cannot output NV12",
                        &e,
                    )
                })?;
        }
        let mut ev = HwEvidence::default();
        // SAFETY: valid reader.
        if let Ok(cur) = unsafe { reader.GetCurrentMediaType(FIRST_VIDEO) }
            // SAFETY: valid media type.
            && let Ok(g) = unsafe { cur.GetGUID(&MF_MT_SUBTYPE) }
        {
            ev.output_subtype = subtype_text(&g);
        }
        // decoder MFT identity
        if let Ok(ex) = reader.cast::<IMFSourceReaderEx>() {
            let mut cat = GUID::zeroed();
            let mut tr = None;
            // SAFETY: valid out-pointers (live locals).
            if unsafe { ex.GetTransformForStream(FIRST_VIDEO, 0, Some(&mut cat), &mut tr) }.is_ok()
                && let Some(t) = tr
            {
                // SAFETY: valid transform; attributes are read-only queries.
                if let Ok(a) = unsafe { t.GetAttributes() } {
                    // SAFETY: valid attribute store (read-only query).
                    ev.d3d11_aware = unsafe { a.GetUINT32(&MF_SA_D3D11_AWARE) }.unwrap_or(0) != 0;
                    let (mut p, mut len) = (PWSTR::null(), 0u32);
                    // SAFETY: valid out-pointers; the allocated string is freed with CoTaskMemFree below.
                    if unsafe {
                        a.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut p, &mut len)
                    }
                    .is_ok()
                        && !p.is_null()
                    {
                        // SAFETY: `p` holds `len` UTF-16 units allocated by COM.
                        ev.decoder_name = String::from_utf16_lossy(unsafe {
                            std::slice::from_raw_parts(p.0, len as usize)
                        });
                        // SAFETY: allocated by the COM task allocator.
                        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(p.0.cast())) };
                    }
                }
            }
        }
        Ok(Self {
            reader,
            size: ni.size,
            fps: ni.fps,
            codec: ni.subtype,
            evidence: ev,
            open_ms: t0.elapsed().as_secs_f64() * 1e3,
            _live: crate::live::Guard::new(&crate::live::VIDEO_SOURCES),
        })
    }

    /// Reads the next frame (blocking); `Ok(None)` at the end of the stream.
    pub fn read_next(&mut self) -> Result<Option<VFrame>, String> {
        for _ in 0..64 {
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample: Option<IMFSample> = None;
            // SAFETY: valid reader; out-pointers are live locals.
            unsafe {
                self.reader.ReadSample(
                    FIRST_VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
            }
            .map_err(|e| err("ReadSample(video)", &e))?;
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                return Ok(None);
            }
            let Some(s) = sample else { continue };
            // SAFETY: valid sample; buffer queries are read-only.
            let tex = unsafe {
                s.GetBufferByIndex(0)
                    .ok()
                    .and_then(|b| b.cast::<IMFDXGIBuffer>().ok())
                    .and_then(|d| {
                        let mut raw = std::ptr::null_mut::<std::ffi::c_void>();
                        d.GetResource(&ID3D11Texture2D::IID, &mut raw).ok()?;
                        if raw.is_null() {
                            return None;
                        }
                        // the call returned an owned reference of the requested interface
                        let t = ID3D11Texture2D::from_raw(raw);
                        let i = d.GetSubresourceIndex().ok()?;
                        Some((t, i))
                    })
            };
            if tex.is_some() {
                self.evidence.gpu_frames += 1;
            } else {
                self.evidence.system_memory_frames += 1;
            }
            return Ok(Some(VFrame::new(ts, tex, FrameOwner::new(s))));
        }
        Err("no sample after 64 empty reads".into())
    }

    /// Seeks to `t` (100 ns): the Source Reader positions at the NEAREST KEYFRAME BEFORE `t`; the caller advances to the exact frame.
    pub fn seek(&mut self, t: i64) -> Result<(), String> {
        // SAFETY: valid reader; PROPVARIANT of type VT_I8 as documented for GUID_NULL (100 ns units).
        unsafe {
            let pv = pv_i64(t);
            self.reader
                .SetCurrentPosition(&GUID::zeroed(), &pv)
                .map_err(|e| err("SetCurrentPosition", &e))
        }
    }
}

/// One audio stream decoded to interleaved f32 stereo 48 kHz.
#[derive(Debug)]
pub struct AudioSource {
    reader: IMFSourceReader,
    stream: u32,
    _live: crate::live::Guard,
}

/// A block of decoded audio.
#[derive(Debug)]
pub struct ABlock {
    /// Presentation time of the first frame, 100 ns.
    pub ts: i64,
    /// Interleaved samples.
    pub data: Vec<f32>,
}

impl AudioSource {
    /// Opens the `ordinal`-th AUDIO stream of the file. MEASURED (Task 007): for MP4 the Source Reader lists the audio streams in REVERSE container
    /// order (index 0 = the last track of the file), for MKV in file order; `reverse = true` counts the ordinal from the end so that logical track 0 is
    /// the first track of the file. The stream index of the Source Reader is NOT a stable track identity.
    pub fn open(path: &str, ordinal: usize, reverse: bool) -> Result<Self, String> {
        let info = inspect(path)?;
        let audio: Vec<u32> = info
            .streams
            .iter()
            .filter(|s| s.kind == Kind::Audio)
            .map(|s| s.index)
            .collect();
        let pos = if reverse {
            audio.len().checked_sub(1 + ordinal)
        } else {
            Some(ordinal)
        };
        let idx = pos
            .and_then(|p| audio.get(p).copied())
            .ok_or_else(|| format!("audio track {ordinal} does not exist"))?;
        Self::open_stream(path, idx)
    }

    /// Opens the audio stream with the Source Reader stream index `idx` (as listed by `inspect`) WITHOUT enumerating the file again (Phase 03-A:
    /// the caller already has the list; every extra `inspect` re-reads the container index, which sits at the END of GG-style MP4 files).
    pub fn open_stream(path: &str, idx: u32) -> Result<Self, String> {
        let reader = open_reader(path, None)?;
        // SAFETY: valid reader and media types.
        unsafe {
            reader
                .SetStreamSelection(ALL_STREAMS, false)
                .map_err(|e| err("deselect all", &e))?;
            reader
                .SetStreamSelection(idx, true)
                .map_err(|e| err("select audio", &e))?;
            let mt = MFCreateMediaType().map_err(|e| err("MFCreateMediaType", &e))?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                .map_err(|e| err("set", &e))?;
            mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)
                .map_err(|e| err("set", &e))?;
            mt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)
                .map_err(|e| err("set", &e))?;
            mt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000)
                .map_err(|e| err("set", &e))?;
            mt.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)
                .map_err(|e| err("set", &e))?;
            mt.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 8)
                .map_err(|e| err("set", &e))?;
            mt.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 384_000)
                .map_err(|e| err("set", &e))?;
            mt.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)
                .map_err(|e| err("set", &e))?;
            reader
                .SetCurrentMediaType(idx, None, &mt)
                .map_err(|e| err("SetCurrentMediaType(float PCM 48k stereo)", &e))?;
        }
        Ok(Self {
            reader,
            stream: idx,
            _live: crate::live::Guard::new(&crate::live::AUDIO_SOURCES),
        })
    }

    /// Reads the next block (blocking); `Ok(None)` at the end.
    pub fn read_next(&mut self) -> Result<Option<ABlock>, String> {
        for _ in 0..64 {
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample: Option<IMFSample> = None;
            // SAFETY: valid reader; out-pointers are live locals.
            unsafe {
                self.reader.ReadSample(
                    self.stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
            }
            .map_err(|e| err("ReadSample(audio)", &e))?;
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                return Ok(None);
            }
            let Some(s) = sample else { continue };
            // SAFETY: valid sample; the buffer is locked for reading and unlocked on every path; the slice covers `len` bytes of f32.
            unsafe {
                let b = s
                    .ConvertToContiguousBuffer()
                    .map_err(|e| err("ConvertToContiguousBuffer", &e))?;
                let (mut p, mut len) = (std::ptr::null_mut::<u8>(), 0u32);
                b.Lock(&mut p, None, Some(&mut len))
                    .map_err(|e| err("Lock", &e))?;
                let n = len as usize / 4;
                let mut v = Vec::with_capacity(n);
                if !p.is_null() && p.align_offset(std::mem::align_of::<f32>()) == 0 {
                    v.extend_from_slice(std::slice::from_raw_parts(p.cast::<f32>(), n));
                } else if !p.is_null() {
                    for i in 0..n {
                        v.push(f32::from_le_bytes([
                            *p.add(i * 4),
                            *p.add(i * 4 + 1),
                            *p.add(i * 4 + 2),
                            *p.add(i * 4 + 3),
                        ]));
                    }
                }
                let _ = b.Unlock();
                return Ok(Some(ABlock { ts, data: v }));
            }
        }
        Err("no audio sample after 64 empty reads".into())
    }

    /// Seeks (audio frames are short, the position is accurate to one encoded frame, ~21 ms for AAC).
    pub fn seek(&mut self, t: i64) -> Result<(), String> {
        // SAFETY: valid reader; VT_I8 position in 100 ns units.
        unsafe {
            let pv = pv_i64(t);
            self.reader
                .SetCurrentPosition(&GUID::zeroed(), &pv)
                .map_err(|e| err("SetCurrentPosition(audio)", &e))
        }
    }
}

/// Decoder MFTs registered for a video codec, as `(hardware?, friendly name)`: what Media Foundation OFFERS on this machine — not proof that the
/// Source Reader uses them for a given file.
pub fn list_video_decoders(codec: &str) -> Result<Vec<(bool, String)>, String> {
    use windows::Win32::Media::MediaFoundation::{
        IMFActivate, MFMediaType_Video, MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_ASYNCMFT,
        MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT,
        MFT_REGISTER_TYPE_INFO, MFTEnumEx, MFVideoFormat_AV1, MFVideoFormat_H264,
        MFVideoFormat_HEVC, MFVideoFormat_VP90,
    };
    startup()?;
    let sub = match codec {
        "h264" => MFVideoFormat_H264,
        "hevc" => MFVideoFormat_HEVC,
        "vp9" => MFVideoFormat_VP90,
        "av1" => MFVideoFormat_AV1,
        other => return Err(format!("unknown codec '{other}'")),
    };
    let input = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: sub,
    };
    let mut out = Vec::new();
    for (hw, flags) in [
        (
            true,
            MFT_ENUM_FLAG_HARDWARE.0 | MFT_ENUM_FLAG_SORTANDFILTER.0,
        ),
        (
            false,
            MFT_ENUM_FLAG_SYNCMFT.0 | MFT_ENUM_FLAG_ASYNCMFT.0 | MFT_ENUM_FLAG_SORTANDFILTER.0,
        ),
    ] {
        let mut pp: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut n = 0u32;
        // SAFETY: valid category/type structure; `pp`/`n` are live locals; the returned array is freed with CoTaskMemFree below.
        let r = unsafe {
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_DECODER,
                windows::Win32::Media::MediaFoundation::MFT_ENUM_FLAG(flags),
                Some(&input),
                None,
                &mut pp,
                &mut n,
            )
        };
        if r.is_err() || pp.is_null() {
            continue;
        }
        // SAFETY: MFTEnumEx returned `n` valid activation objects at `pp`; each is read once, then the array memory is released.
        unsafe {
            let items = std::slice::from_raw_parts_mut(pp, n as usize);
            for it in items.iter_mut() {
                if let Some(a) = it.take() {
                    let (mut p, mut len) = (PWSTR::null(), 0u32);
                    let name = if a
                        .GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut p, &mut len)
                        .is_ok()
                        && !p.is_null()
                    {
                        let s =
                            String::from_utf16_lossy(std::slice::from_raw_parts(p.0, len as usize));
                        windows::Win32::System::Com::CoTaskMemFree(Some(p.0.cast()));
                        s
                    } else {
                        "?".to_string()
                    };
                    out.push((hw, name));
                }
            }
            windows::Win32::System::Com::CoTaskMemFree(Some(pp.cast()));
        }
    }
    Ok(out)
}
