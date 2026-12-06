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
use std::path::{Path, PathBuf};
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
/// `AVIO_FLAG_WRITE`.
pub const AVIO_WRITE: c_int = 2;
/// `AV_PKT_FLAG_KEY`.
pub const PKT_KEY: c_int = 1;
/// `AV_DICT_IGNORE_SUFFIX`.
pub const DICT_IGNORE_SUFFIX: c_int = 2;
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
    /// `AVFormatContext.pb` (the output `AVIOContext*`, remux).
    pub const FMT_PB: usize = 32;
    /// `AVFormatContext.metadata`.
    pub const FMT_METADATA: usize = 192;
    /// `AVFormatContext.iformat` and `AVInputFormat.name`.
    pub const FMT_IFORMAT: usize = 8;
    /// See [`FMT_IFORMAT`].
    pub const IFMT_NAME: usize = 0;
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
    pub const PKT_DTS: usize = 16;
    pub const PKT_SIZE: usize = 32;
    pub const PKT_DURATION: usize = 64;
    pub const PKT_POS: usize = 72;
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
            /// The verified DLL files, held open WITHOUT write/delete sharing from the hash until the `Api` is dropped (see [`verify_pinned`]).
            _guards: Vec<std::fs::File>,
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
            _guards: Vec::new(),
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
    av_dict_set: "av_dict_set" => fn(*mut Ptr, *const c_char, *const c_char, c_int) -> c_int,
    av_dict_free: "av_dict_free" => fn(*mut Ptr),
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
    avformat_alloc_output_context2: "avformat_alloc_output_context2" => fn(*mut Ptr, Ptr, *const c_char, *const c_char) -> c_int,
    avformat_new_stream: "avformat_new_stream" => fn(Ptr, Ptr) -> Ptr,
    avcodec_parameters_copy: "avcodec_parameters_copy" => fn(Ptr, Ptr) -> c_int,
    avio_open2: "avio_open2" => fn(*mut Ptr, *const c_char, c_int, Ptr, *mut Ptr) -> c_int,
    avio_closep: "avio_closep" => fn(*mut Ptr) -> c_int,
    avformat_write_header: "avformat_write_header" => fn(Ptr, *mut Ptr) -> c_int,
    av_interleaved_write_frame: "av_interleaved_write_frame" => fn(Ptr, Ptr) -> c_int,
    av_write_trailer: "av_write_trailer" => fn(Ptr) -> c_int,
    avformat_free_context: "avformat_free_context" => fn(Ptr),
}

/// The DLLs the offsets of [`off`] were verified against, with the SHA-256 of the exact binaries (BtbN `n8.1.3-1018-g945159fc5b-20261130`, win64, LGPL,
/// shared; `scripts/check-ffmpeg-offsets.ps1` compiles the offsets against the headers of this very build). A DLL with any other content is refused:
/// matching ABI numbers do not prove that the hand-written offsets are valid for another binary.
pub const PINNED_DLLS: [(&str, &str); 4] = [
    (
        "avutil-60.dll",
        "0B1870622B21D574C1A3A47E4D3F8CD60A01F699C2EEFB8ED6A1798E641E107D",
    ),
    (
        "swresample-6.dll",
        "A2678653B0111DA64B1514A995265CE0F7B055C7B71AADE6D293D1C8FD38FA16",
    ),
    (
        "avcodec-62.dll",
        "20C9273F71FD94BB9B55B6F57493101C1BF211A02A4B987E77E4707D9EEF0DA0",
    ),
    (
        "avformat-62.dll",
        "B8CD8FB5ED6CD12825B1C4BD2B5F62F04120A8214EE6A969B861F0F40CD56C04",
    ),
];

/// Resolves the DLL folder to a canonical, absolute, non-verbatim directory. Refuses relative paths, files and missing folders: the loader is never
/// handed anything that could be resolved against the current directory or `PATH`.
pub fn canonical_dll_dir(dir: &Path) -> Result<PathBuf, String> {
    if !dir.is_absolute() {
        return Err(format!(
            "the FFmpeg folder must be an absolute path: {}",
            dir.display()
        ));
    }
    let c =
        std::fs::canonicalize(dir).map_err(|e| format!("FFmpeg folder {}: {e}", dir.display()))?;
    if !c.is_dir() {
        return Err(format!("not a folder: {}", c.display()));
    }
    // verbatim drive path -> plain drive path (the search-path flags of the loader want a plain path); UNC verbatim paths stay as they are
    let s = c.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\")
        && rest.len() > 2
        && rest.as_bytes()[1] == b':'
    {
        return Ok(PathBuf::from(rest));
    }
    Ok(c)
}

/// `FILE_ATTRIBUTE_REPARSE_POINT`.
const ATTR_REPARSE_POINT: u32 = 0x400;
/// `FILE_FLAG_OPEN_REPARSE_POINT`: open a link itself instead of following it, so that a link is SEEN (and refused) rather than silently resolved.
const FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
/// `FILE_SHARE_READ` only: nobody else can open the file for writing, delete it or rename it while our handle exists.
const SHARE_READ_ONLY: u32 = 1;

/// A verified file: the path and the handle that keeps it unchanged.
#[derive(Debug)]
pub struct PinnedFile {
    /// Absolute canonical path of the file.
    pub path: PathBuf,
    /// Open handle without write/delete sharing; hashed through this very handle.
    pub guard: std::fs::File,
}

/// Checks the files of `dir` against `pins` (regular files, no links/reparse points, exact SHA-256).
///
/// Time-of-check/time-of-use (L-82): every file is opened ONCE, with `FILE_SHARE_READ` only (so no other process can write to, replace, delete or rename
/// it, nor rename its folder, while the handle exists), hashed through that same handle, and the handle is returned to be kept open across the load and
/// for the lifetime of the loaded library. The bytes that were checked are therefore the bytes that the loader maps. The folder itself and every DLL
/// must not be a reparse point (symbolic link, junction). A process that already has the file open for writing makes the open fail (sharing violation):
/// refused, not ignored.
pub fn verify_pinned(dir: &Path, pins: &[(&str, &str)]) -> Result<Vec<PinnedFile>, String> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let dmd = std::fs::symlink_metadata(dir).map_err(|e| format!("FFmpeg folder: {e}"))?;
    if dmd.file_attributes() & ATTR_REPARSE_POINT != 0 {
        return Err("the FFmpeg folder is a link/reparse point (refused)".into());
    }
    let mut out = Vec::new();
    for (name, want) in pins {
        let p = dir.join(name);
        let mut f = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_ONLY)
            .custom_flags(FLAG_OPEN_REPARSE_POINT)
            .open(&p)
            .map_err(|e| format!("{name}: cannot open for exclusive verification: {e}"))?;
        let md = f.metadata().map_err(|e| format!("{name}: {e}"))?;
        if !md.is_file() || md.file_attributes() & ATTR_REPARSE_POINT != 0 {
            return Err(format!("{name} is not a regular file (links are refused)"));
        }
        let got = crate::sha256::sha256_reader(&mut f).map_err(|e| format!("{name}: {e}"))?;
        if !got.eq_ignore_ascii_case(want) {
            return Err(format!(
                "{name} is not the verified build (SHA-256 {got}, expected {want}); the FFI offsets are only verified for the pinned binaries"
            ));
        }
        out.push(PinnedFile { path: p, guard: f });
    }
    Ok(out)
}

impl Api {
    /// Loads the four libraries from `dir` and binds the functions. The folder must be absolute; the four DLLs must be the pinned binaries
    /// ([`PINNED_DLLS`]); they are loaded by full path with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32` (dependencies resolve only
    /// in that folder and System32, never in `PATH` or the current directory). Refuses a build with other major versions, a GPL/nonfree build and a build
    /// whose licence is not LGPL.
    pub fn load(dir: &Path) -> Result<Arc<Api>, String> {
        let dir = canonical_dll_dir(dir)?;
        let pinned = verify_pinned(&dir, &PINNED_DLLS)?;
        let before = crate::loadcheck::loaded_modules()?;
        let mut libs = Vec::new();
        let mut guards = Vec::new();
        for PinnedFile { path: p, guard } in pinned {
            let name = p
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            // SAFETY: loading a DLL runs its initialisation code. The file was just hashed and equals the pinned, verified FFmpeg binary; the path is
            // absolute and canonical; the flags restrict the search for its dependencies to the DLL's own folder and System32 (no PATH, no current
            // directory). FFmpeg's DLL initialisation has no side effects beyond the process. Time-of-check/time-of-use: the hash was computed through
            // a handle that denies write/delete/rename sharing and that is kept in `guards` until after the load (and then for the life of the `Api`),
            // so the verified bytes are the loaded bytes; the modules that really got loaded are checked below (`loadcheck`).
            let lib = unsafe {
                libloading::os::windows::Library::load_with_flags(
                    &p,
                    libloading::os::windows::LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR
                        | libloading::os::windows::LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            }
            .map_err(|e| format!("cannot load {name}: {e}"))?;
            libs.push(Library::from(lib));
            guards.push(guard);
        }
        // the modules that REALLY came in: our four from the canonical folder, nothing else from that folder, nothing from a writable search location
        crate::loadcheck::verify_loaded(&dir, &PINNED_DLLS, &before)?;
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
            av_dict_set: fn(*mut Ptr, *const c_char, *const c_char, c_int) -> c_int,
            av_dict_free: fn(*mut Ptr),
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
            avformat_alloc_output_context2: fn(*mut Ptr, Ptr, *const c_char, *const c_char) -> c_int,
            avformat_new_stream: fn(Ptr, Ptr) -> Ptr,
            avcodec_parameters_copy: fn(Ptr, Ptr) -> c_int,
            avio_open2: fn(*mut Ptr, *const c_char, c_int, Ptr, *mut Ptr) -> c_int,
            avio_closep: fn(*mut Ptr) -> c_int,
            avformat_write_header: fn(Ptr, *mut Ptr) -> c_int,
            av_interleaved_write_frame: fn(Ptr, Ptr) -> c_int,
            av_write_trailer: fn(Ptr) -> c_int,
            avformat_free_context: fn(Ptr),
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
        let mut api = api;
        api._guards = guards;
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

    /// Every entry of an `AVDictionary*` (key, value), in dictionary order. Null gives an empty list.
    pub(crate) fn dict_all(&self, dict: Ptr) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if dict.is_null() {
            return out;
        }
        let empty = c"";
        let mut prev: Ptr = std::ptr::null_mut();
        // bounded: a dictionary cannot hold more entries than this in any file we accept
        for _ in 0..4096 {
            // SAFETY: valid dictionary owned by its context; an empty key with AV_DICT_IGNORE_SUFFIX iterates all entries; `prev` is the previous
            // entry (or null), still valid because nothing modifies the dictionary during the iteration; the entry strings are copied immediately.
            unsafe {
                let e = (self.av_dict_get)(dict, empty.as_ptr(), prev, DICT_IGNORE_SUFFIX);
                if e.is_null() {
                    break;
                }
                let k: *const c_char = rd(e.cast::<u8>(), off::DICT_KEY);
                let v: *const c_char = rd(e.cast::<u8>(), off::DICT_VALUE);
                out.push((cstr(k), cstr(v)));
                prev = e;
            }
        }
        out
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
