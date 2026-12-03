//! Narrow hand-written FFI to FFmpeg n8.1 (libavutil 60, libavcodec 62, libavformat 62, libswresample 6), loaded at run time.
//!
//! WHY hand-written and dynamic (Task 012, owner-approved variant B1): no binding crate (their licences/MSRV/bindgen+libclang cost), no import
//! libraries or headers in the build, DLLs stay outside the repository and are located at run time.
//!
//! ABI SAFETY. FFmpeg's public structs are accessed through the byte offsets below. They were produced by compiling `offsetof` for every field
//! against the headers of the very build that is supported (`tools/ffmpeg-lgpl`, n8.1.3-1018, win64) and are valid only for the major versions
//! checked in [`Api::load`] (a different major version is REFUSED, never used with guessed offsets). `tests/ffprobe_crosscheck.rs` compares what these
//! offsets read with the independent `ffprobe`. The build must be LGPL and must not be GPL/nonfree: `avutil_license()`/`avutil_configuration()` are
//! checked at load time.
//!
//! All `unsafe` of the crate is in this file and in `lib.rs`; every block has a `SAFETY` comment and is listed in `docs/UNSAFE_INVENTORY.md`.

#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::sync::Arc;

use libloading::Library;

/// Opaque FFmpeg pointer.
pub type Ptr = *mut c_void;

/// `AVERROR_EOF`.
pub const AVERROR_EOF: c_int = -541_478_725;
/// `AVERROR(EAGAIN)` (UCRT: `EAGAIN` = 11).
pub const AVERROR_EAGAIN: c_int = -11;
/// `AV_NOPTS_VALUE`.
pub const NOPTS: i64 = i64::MIN;
/// `AV_PIX_FMT_D3D11` (decoder output in a D3D11 texture array).
pub const PIX_D3D11: c_int = 171;
/// `AV_PIX_FMT_D3D11VA_VLD` (legacy hwaccel format; never chosen).
pub const PIX_D3D11VA_VLD: c_int = 116;
/// `AV_PIX_FMT_DXVA2_VLD`.
pub const PIX_DXVA2_VLD: c_int = 51;
/// `AV_HWDEVICE_TYPE_D3D11VA`.
pub const HWDEVICE_D3D11VA: c_int = 7;
/// `AVSEEK_FLAG_BACKWARD`.
pub const SEEK_BACKWARD: c_int = 1;
/// `AVMEDIA_TYPE_VIDEO` / `AVMEDIA_TYPE_AUDIO`.
pub const MEDIA_VIDEO: c_int = 0;
/// See [`MEDIA_VIDEO`].
pub const MEDIA_AUDIO: c_int = 1;
/// `AV_SAMPLE_FMT_FLT` (interleaved f32).
pub const SAMPLE_FLT: c_int = 3;
/// `AVDISCARD_ALL`.
pub const DISCARD_ALL: c_int = 48;
/// `AV_CODEC_ID_HEVC` / `AV_CODEC_ID_H264`.
pub const CODEC_HEVC: c_int = 173;
/// See [`CODEC_HEVC`].
pub const CODEC_H264: c_int = 27;

/// Byte offsets (from the headers of the supported build, see the module comment).
pub mod off {
    pub const FMT_NB_STREAMS: usize = 44;
    pub const FMT_STREAMS: usize = 48;
    pub const FMT_DURATION: usize = 104;
    pub const FMT_START_TIME: usize = 96;
    pub const STREAM_INDEX: usize = 8;
    pub const STREAM_ID: usize = 12;
    pub const STREAM_CODECPAR: usize = 16;
    pub const STREAM_TIME_BASE: usize = 32;
    pub const STREAM_START_TIME: usize = 40;
    pub const STREAM_DISCARD: usize = 68;
    pub const STREAM_METADATA: usize = 80;
    pub const STREAM_AVG_FRAME_RATE: usize = 88;
    pub const STREAM_R_FRAME_RATE: usize = 204;
    pub const PAR_CODEC_TYPE: usize = 0;
    pub const PAR_CODEC_ID: usize = 4;
    pub const PAR_FORMAT: usize = 44;
    pub const PAR_WIDTH: usize = 72;
    pub const PAR_HEIGHT: usize = 76;
    pub const PAR_SAMPLE_RATE: usize = 152;
    pub const PAR_CH_NB: usize = 128 + 4;
    pub const PKT_PTS: usize = 8;
    pub const PKT_STREAM_INDEX: usize = 36;
    pub const PKT_FLAGS: usize = 40;
    pub const FRAME_DATA: usize = 0;
    pub const FRAME_NB_SAMPLES: usize = 112;
    pub const FRAME_WIDTH: usize = 104;
    pub const FRAME_HEIGHT: usize = 108;
    pub const FRAME_FORMAT: usize = 116;
    pub const FRAME_PTS: usize = 136;
    pub const FRAME_BEST_EFFORT: usize = 304;
    pub const FRAME_SAMPLE_RATE: usize = 180;
    pub const FRAME_CH_LAYOUT: usize = 384;
    pub const FRAME_EXTENDED_DATA: usize = 96;
    pub const CTX_GET_FORMAT: usize = 192;
    pub const CTX_HW_DEVICE_CTX: usize = 560;
    pub const CTX_THREAD_COUNT: usize = 656;
    pub const CTX_PKT_TIMEBASE: usize = 92;
    pub const CTX_OPAQUE: usize = 48;
    pub const CTX_EXTRA_HW_FRAMES: usize = 572;
    pub const HWDEV_HWCTX: usize = 16;
    pub const D3D11DEV_DEVICE: usize = 0;
    pub const D3D11DEV_BIND_FLAGS: usize = 56;
    pub const DICT_KEY: usize = 0;
    pub const DICT_VALUE: usize = 8;
    /// `sizeof(AVChannelLayout)`.
    pub const CH_LAYOUT_SIZE: usize = 24;
}

macro_rules! api {
    ($( $field:ident : $name:literal => fn($($a:ty),*) $(-> $r:ty)? ),* $(,)?) => {
        /// The loaded libraries and the functions used.
        #[derive(Debug)]
        pub struct Api {
            _libs: Vec<Library>,
            // SAFETY: each field is a plain C function pointer resolved from the library kept alive in `_libs` (never unloaded while the `Api` exists);
            // every call site documents the contract of the function it calls.
            $( pub $field: unsafe extern "C" fn($($a),*) $(-> $r)?, )*
        }
        impl Api {
            fn bind(libs: &[Library]) -> Result<Vec<usize>, String> {
                let mut v = Vec::new();
                $(
                    let mut found = None;
                    for l in libs {
                        // SAFETY: the symbol is looked up by name in a library that stays loaded in `Api::_libs`; the type is the C prototype
                        // from the FFmpeg headers; the pointer value is copied out and only used while `_libs` is alive.
                        if let Ok(s) = unsafe { l.get::<unsafe extern "C" fn($($a),*) $(-> $r)?>(concat!($name, "\0").as_bytes()) } {
                            found = Some(*s as usize);
                            break;
                        }
                    }
                    v.push(found.ok_or_else(|| format!("FFmpeg symbol {} not found", $name))?);
                )*
                Ok(v)
            }
        }
    };
}

// `fn` fields are filled from the address table by `Api::load` (transmute from usize, same prototype as bound above).
macro_rules! assemble {
    ($libs:expr, $addrs:expr; $( $field:ident : fn($($a:ty),*) $(-> $r:ty)? ),* $(,)?) => {{
        let mut it = $addrs.into_iter();
        Api {
            _libs: $libs,
            $( $field: {
                let addr = it.next().ok_or("internal: symbol table too short")?;
                // SAFETY: `addr` is the address of the exported function bound with exactly this prototype in `bind` (same order).
                unsafe { std::mem::transmute::<usize, unsafe extern "C" fn($($a),*) $(-> $r)?>(addr) }
            }, )*
        }
    }};
}

api! {
    avutil_version: "avutil_version" => fn() -> u32,
    avutil_license: "avutil_license" => fn() -> *const c_char,
    avutil_configuration: "avutil_configuration" => fn() -> *const c_char,
    av_log_set_level: "av_log_set_level" => fn(c_int),
    av_strerror: "av_strerror" => fn(c_int, *mut c_char, usize) -> c_int,
    av_frame_alloc: "av_frame_alloc" => fn() -> Ptr,
    av_frame_free: "av_frame_free" => fn(*mut Ptr),
    av_hwdevice_ctx_alloc: "av_hwdevice_ctx_alloc" => fn(c_int) -> Ptr,
    av_hwdevice_ctx_init: "av_hwdevice_ctx_init" => fn(Ptr) -> c_int,
    av_buffer_ref: "av_buffer_ref" => fn(Ptr) -> Ptr,
    av_buffer_unref: "av_buffer_unref" => fn(*mut Ptr),
    av_dict_get: "av_dict_get" => fn(Ptr, *const c_char, Ptr, c_int) -> Ptr,
    av_channel_layout_default: "av_channel_layout_default" => fn(Ptr, c_int),
    av_channel_layout_uninit: "av_channel_layout_uninit" => fn(Ptr),
    swresample_version: "swresample_version" => fn() -> u32,
    swr_alloc_set_opts2: "swr_alloc_set_opts2" => fn(*mut Ptr, Ptr, c_int, c_int, Ptr, c_int, c_int, c_int, Ptr) -> c_int,
    swr_init: "swr_init" => fn(Ptr) -> c_int,
    swr_convert: "swr_convert" => fn(Ptr, *mut *mut u8, c_int, *const *const u8, c_int) -> c_int,
    swr_free: "swr_free" => fn(*mut Ptr),
    avcodec_version: "avcodec_version" => fn() -> u32,
    avcodec_find_decoder: "avcodec_find_decoder" => fn(c_int) -> Ptr,
    avcodec_alloc_context3: "avcodec_alloc_context3" => fn(Ptr) -> Ptr,
    avcodec_parameters_to_context: "avcodec_parameters_to_context" => fn(Ptr, Ptr) -> c_int,
    avcodec_open2: "avcodec_open2" => fn(Ptr, Ptr, *mut Ptr) -> c_int,
    avcodec_send_packet: "avcodec_send_packet" => fn(Ptr, Ptr) -> c_int,
    avcodec_receive_frame: "avcodec_receive_frame" => fn(Ptr, Ptr) -> c_int,
    avcodec_flush_buffers: "avcodec_flush_buffers" => fn(Ptr),
    avcodec_free_context: "avcodec_free_context" => fn(*mut Ptr),
    avcodec_get_name: "avcodec_get_name" => fn(c_int) -> *const c_char,
    av_packet_alloc: "av_packet_alloc" => fn() -> Ptr,
    av_packet_free: "av_packet_free" => fn(*mut Ptr),
    av_packet_unref: "av_packet_unref" => fn(Ptr),
    avformat_version: "avformat_version" => fn() -> u32,
    avformat_open_input: "avformat_open_input" => fn(*mut Ptr, *const c_char, Ptr, *mut Ptr) -> c_int,
    avformat_find_stream_info: "avformat_find_stream_info" => fn(Ptr, *mut Ptr) -> c_int,
    av_read_frame: "av_read_frame" => fn(Ptr, Ptr) -> c_int,
    av_seek_frame: "av_seek_frame" => fn(Ptr, c_int, i64, c_int) -> c_int,
    avformat_close_input: "avformat_close_input" => fn(*mut Ptr),
}

impl Api {
    /// Loads the four libraries from `dir` and binds the functions. Refuses a build with other major versions, a GPL/nonfree build and a build whose
    /// licence is not LGPL.
    pub fn load(dir: &Path) -> Result<Arc<Api>, String> {
        let mut libs = Vec::new();
        // order matters on Windows only for readability; LOAD_WITH_ALTERED_SEARCH_PATH makes dependent DLLs resolve in the same folder
        for name in [
            "avutil-60.dll",
            "swresample-6.dll",
            "avcodec-62.dll",
            "avformat-62.dll",
        ] {
            let p = dir.join(name);
            // SAFETY: loading a DLL runs its initialisation code. The path is an explicit file in the folder the user configured for the decoder
            // backend (never searched in PATH or the current directory); FFmpeg's DLL initialisation has no side effects beyond the process.
            let lib = unsafe {
                libloading::os::windows::Library::load_with_flags(
                    &p,
                    libloading::os::windows::LOAD_WITH_ALTERED_SEARCH_PATH,
                )
            }
            .map_err(|e| format!("cannot load {name}: {e}"))?;
            libs.push(Library::from(lib));
        }
        let addrs = Api::bind(&libs)?;
        let api = assemble!(libs, addrs;
            avutil_version: fn() -> u32,
            avutil_license: fn() -> *const c_char,
            avutil_configuration: fn() -> *const c_char,
            av_log_set_level: fn(c_int),
            av_strerror: fn(c_int, *mut c_char, usize) -> c_int,
            av_frame_alloc: fn() -> Ptr,
            av_frame_free: fn(*mut Ptr),
            av_hwdevice_ctx_alloc: fn(c_int) -> Ptr,
            av_hwdevice_ctx_init: fn(Ptr) -> c_int,
            av_buffer_ref: fn(Ptr) -> Ptr,
            av_buffer_unref: fn(*mut Ptr),
            av_dict_get: fn(Ptr, *const c_char, Ptr, c_int) -> Ptr,
            av_channel_layout_default: fn(Ptr, c_int),
            av_channel_layout_uninit: fn(Ptr),
            swresample_version: fn() -> u32,
            swr_alloc_set_opts2: fn(*mut Ptr, Ptr, c_int, c_int, Ptr, c_int, c_int, c_int, Ptr) -> c_int,
            swr_init: fn(Ptr) -> c_int,
            swr_convert: fn(Ptr, *mut *mut u8, c_int, *const *const u8, c_int) -> c_int,
            swr_free: fn(*mut Ptr),
            avcodec_version: fn() -> u32,
            avcodec_find_decoder: fn(c_int) -> Ptr,
            avcodec_alloc_context3: fn(Ptr) -> Ptr,
            avcodec_parameters_to_context: fn(Ptr, Ptr) -> c_int,
            avcodec_open2: fn(Ptr, Ptr, *mut Ptr) -> c_int,
            avcodec_send_packet: fn(Ptr, Ptr) -> c_int,
            avcodec_receive_frame: fn(Ptr, Ptr) -> c_int,
            avcodec_flush_buffers: fn(Ptr),
            avcodec_free_context: fn(*mut Ptr),
            avcodec_get_name: fn(c_int) -> *const c_char,
            av_packet_alloc: fn() -> Ptr,
            av_packet_free: fn(*mut Ptr),
            av_packet_unref: fn(Ptr),
            avformat_version: fn() -> u32,
            avformat_open_input: fn(*mut Ptr, *const c_char, Ptr, *mut Ptr) -> c_int,
            avformat_find_stream_info: fn(Ptr, *mut Ptr) -> c_int,
            av_read_frame: fn(Ptr, Ptr) -> c_int,
            av_seek_frame: fn(Ptr, c_int, i64, c_int) -> c_int,
            avformat_close_input: fn(*mut Ptr),
        );
        // SAFETY: plain version/licence getters without arguments, valid after the libraries loaded.
        let (vu, vc, vf, vs) = unsafe {
            (
                (api.avutil_version)() >> 16,
                (api.avcodec_version)() >> 16,
                (api.avformat_version)() >> 16,
                (api.swresample_version)() >> 16,
            )
        };
        if (vu, vc, vf, vs) != (60, 62, 62, 6) {
            return Err(format!(
                "unsupported FFmpeg ABI: avutil {vu}, avcodec {vc}, avformat {vf}, swresample {vs} (supported: 60/62/62/6, FFmpeg n8.1)"
            ));
        }
        // SAFETY: both functions return pointers to static NUL-terminated strings owned by the library.
        let (lic, conf) = unsafe {
            (
                cstr((api.avutil_license)()),
                cstr((api.avutil_configuration)()),
            )
        };
        if !lic.starts_with("LGPL")
            || conf.contains("--enable-gpl")
            || conf.contains("--enable-nonfree")
        {
            return Err(format!(
                "refused: the FFmpeg build is not a plain LGPL build (licence '{lic}')"
            ));
        }
        // SAFETY: plain setter; quiet logging (errors are reported through return codes).
        unsafe { (api.av_log_set_level)(16) };
        Ok(Arc::new(api))
    }

    /// Text of an FFmpeg error code.
    pub fn err(&self, code: c_int) -> String {
        let mut buf = [0 as c_char; 160];
        // SAFETY: the buffer is 160 bytes and its length is passed; av_strerror always NUL-terminates.
        unsafe {
            (self.av_strerror)(code, buf.as_mut_ptr(), buf.len());
            format!("{} ({code})", cstr(buf.as_ptr()))
        }
    }

    /// Reads a metadata tag (`key`) of an `AVDictionary*`.
    pub(crate) fn dict_get(&self, dict: Ptr, key: &str) -> Option<String> {
        if dict.is_null() {
            return None;
        }
        let k = CString::new(key).ok()?;
        // SAFETY: valid dictionary pointer owned by the format context, NUL-terminated key; the entry (if any) is read before anything modifies the dictionary.
        unsafe {
            let e = (self.av_dict_get)(dict, k.as_ptr(), std::ptr::null_mut(), 0);
            if e.is_null() {
                return None;
            }
            let v: *const c_char = rd(e.cast::<u8>(), off::DICT_VALUE);
            (!v.is_null()).then(|| cstr(v))
        }
    }

    /// Name of a codec id.
    pub fn codec_name(&self, id: c_int) -> String {
        // SAFETY: returns a static string for any id.
        unsafe { cstr((self.avcodec_get_name)(id)) }
    }
}

/// Copies a NUL-terminated C string.
///
/// # Safety
/// `p` must be null or point to a NUL-terminated string.
pub unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: guaranteed by the caller.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// Reads a `T` at byte offset `o` of the struct at `base` (unaligned read).
///
/// # Safety
/// `base` must point to a live FFmpeg struct of the supported ABI that contains a `T` at offset `o`.
pub unsafe fn rd<T: Copy>(base: *const u8, o: usize) -> T {
    // SAFETY: guaranteed by the caller.
    unsafe { std::ptr::read_unaligned(base.add(o).cast::<T>()) }
}

/// Writes a `T` at byte offset `o` of the struct at `base` (unaligned write).
///
/// # Safety
/// `base` must point to a live, exclusively accessed FFmpeg struct of the supported ABI that contains a `T` at offset `o`.
pub unsafe fn wr<T: Copy>(base: *mut u8, o: usize, v: T) {
    // SAFETY: guaranteed by the caller.
    unsafe { std::ptr::write_unaligned(base.add(o).cast::<T>(), v) }
}

/// `AVRational` converted to 100 ns units for a timestamp.
pub fn to_hns(ts: i64, num: i32, den: i32) -> i64 {
    if ts == NOPTS || den == 0 {
        return NOPTS;
    }
    (i128::from(ts) * i128::from(num) * 10_000_000 / i128::from(den)) as i64
}

/// 100 ns to a timestamp of the time base `num/den` (rounded down).
pub fn from_hns(hns: i64, num: i32, den: i32) -> i64 {
    if num == 0 {
        return 0;
    }
    (i128::from(hns) * i128::from(den) / (10_000_000 * i128::from(num))) as i64
}
