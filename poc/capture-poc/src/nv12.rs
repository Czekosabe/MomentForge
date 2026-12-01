//! GPU conversion BGRA -> NV12 with the D3D11 video processor (Task 006, P01-D). EXPERIMENTAL.
//!
//! The conversion stays on the GPU (no read-back): input = a `B8G8R8A8` texture (WGC copy or generator target), output = an
//! application-owned `NV12` texture from a small ring. Colour handling is explicit and recorded in the reports: the source is
//! sRGB-like full-range RGB; the output is YCbCr BT.709 with the NOMINAL (limited) range 16-235 — the usual choice for H.264/HEVC
//! video. `readback_nv12` exists ONLY for the reference frames of the quality measurement (never in the normal path).

#![allow(unsafe_code)] // D3D11 video-processor calls; SAFETY comments below (docs/UNSAFE_INVENTORY.md)

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
    D3D11_VIDEO_PROCESSOR_COLOR_SPACE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
    D3D11_VPIV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2D, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D, ID3D11VideoContext, ID3D11VideoDevice,
    ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC};
use windows::core::Interface;

/// Description of the colour handling, copied into every report.
pub const COLOR_DESCRIPTION: &str = "input BGRA full-range RGB (sRGB-like); output NV12 YCbCr BT.709, nominal range 16-235 (limited); conversion on the GPU (D3D11 video processor)";

/// BGRA -> NV12 converter for one frame size.
#[derive(Debug)]
pub struct Nv12Converter {
    device: ID3D11Device,
    vctx: ID3D11VideoContext,
    vdev: ID3D11VideoDevice,
    enumr: ID3D11VideoProcessorEnumerator,
    vp: ID3D11VideoProcessor,
    w: u32,
    h: u32,
}

impl Nv12Converter {
    /// Creates the converter on `device`/`ctx` (the same objects that render or copy the input).
    pub fn new(
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        w: u32,
        h: u32,
        fps: (u32, u32),
    ) -> Result<Self, String> {
        let vdev: ID3D11VideoDevice = device
            .cast()
            .map_err(|e| format!("ID3D11VideoDevice: {e}"))?;
        let vctx: ID3D11VideoContext =
            ctx.cast().map_err(|e| format!("ID3D11VideoContext: {e}"))?;
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: DXGI_RATIONAL {
                Numerator: fps.0,
                Denominator: fps.1,
            },
            InputWidth: w,
            InputHeight: h,
            OutputFrameRate: DXGI_RATIONAL {
                Numerator: fps.0,
                Denominator: fps.1,
            },
            OutputWidth: w,
            OutputHeight: h,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        // SAFETY: valid video device and descriptor; the returned interfaces are owned by the result.
        let enumr = unsafe { vdev.CreateVideoProcessorEnumerator(&desc) }
            .map_err(|e| format!("CreateVideoProcessorEnumerator: {e}"))?;
        // SAFETY: valid enumerator; rate-conversion index 0 always exists.
        let vp = unsafe { vdev.CreateVideoProcessor(&enumr, 0) }
            .map_err(|e| format!("CreateVideoProcessor: {e}"))?;
        // input: full-range RGB; output: BT.709 YCbCr, nominal (limited) range. Bit layout of the packed struct:
        // Usage:1, RGB_Range:1, YCbCr_Matrix:1, YCbCr_xvYCC:1, Nominal_Range:2 (1 = 16-235, 2 = 0-255).
        let input_cs = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0 }; // RGB_Range 0 = full
        let output_cs = D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
            _bitfield: (1 << 2) | (1 << 4),
        }; // matrix 1 = BT.709, nominal range 1 = 16-235
        // SAFETY: valid context/processor; the colour-space structs are live locals.
        unsafe {
            vctx.VideoProcessorSetStreamColorSpace(&vp, 0, &input_cs);
            vctx.VideoProcessorSetOutputColorSpace(&vp, &output_cs);
        }
        Ok(Self {
            device: device.clone(),
            vctx,
            vdev,
            enumr,
            vp,
            w,
            h,
        })
    }

    /// Creates one NV12 texture suitable as converter output (and as encoder input).
    pub fn create_nv12_texture(&self) -> Result<ID3D11Texture2D, String> {
        let d = D3D11_TEXTURE2D_DESC {
            Width: self.w,
            Height: self.h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let mut t = None;
        // SAFETY: valid device and descriptor; `t` is a live local.
        unsafe { self.device.CreateTexture2D(&d, None, Some(&mut t)) }
            .map_err(|e| format!("CreateTexture2D(NV12): {e}"))?;
        t.ok_or_else(|| "no NV12 texture".to_string())
    }

    /// Converts `src` (BGRA, same size) into `dst` (NV12). Queued on the immediate context in order with the caller's work.
    pub fn convert(&self, src: &ID3D11Texture2D, dst: &ID3D11Texture2D) -> Result<(), String> {
        let iv_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: 0,
                },
            },
        };
        let ov_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
            },
        };
        let mut iv = None;
        let mut ov = None;
        // SAFETY: valid video device, textures created on the same device, enumerator and descriptors; out-params are locals.
        unsafe {
            self.vdev
                .CreateVideoProcessorInputView(src, &self.enumr, &iv_desc, Some(&mut iv))
                .map_err(|e| {
                    let mut d = D3D11_TEXTURE2D_DESC::default();
                    src.GetDesc(&mut d);
                    format!(
                        "CreateVideoProcessorInputView: {e} (source {}x{} format {} bind 0x{:X} usage {} misc 0x{:X} array {}; converter {}x{})",
                        d.Width, d.Height, d.Format.0, d.BindFlags, d.Usage.0, d.MiscFlags, d.ArraySize, self.w, self.h
                    )
                })?;
            self.vdev
                .CreateVideoProcessorOutputView(dst, &self.enumr, &ov_desc, Some(&mut ov))
                .map_err(|e| format!("CreateVideoProcessorOutputView: {e}"))?;
        }
        let stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: std::mem::ManuallyDrop::new(iv),
            ..Default::default()
        };
        let ov = ov.ok_or("no output view")?;
        // SAFETY: valid context/processor/view; `stream` holds an owned input view for the duration of the call, which is
        // dropped right after (ManuallyDrop was only used to satisfy the struct layout).
        let r = unsafe {
            self.vctx
                .VideoProcessorBlt(&self.vp, &ov, 0, std::slice::from_ref(&stream))
        };
        drop(std::mem::ManuallyDrop::into_inner(stream.pInputSurface));
        r.map_err(|e| format!("VideoProcessorBlt: {e}"))
    }

    /// Frame size.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }
}

/// Reads one NV12 texture back into a tightly packed `w*h*3/2` byte vector (Y plane then interleaved UV). REFERENCE FRAMES ONLY.
pub fn readback_nv12(
    device: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    w: u32,
    h: u32,
) -> Result<Vec<u8>, String> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_NV12,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..Default::default()
    };
    let mut stg = None;
    // SAFETY: valid device and descriptor; `stg` is a live local.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut stg)) }
        .map_err(|e| format!("staging NV12: {e}"))?;
    let stg = stg.ok_or("no staging texture")?;
    let mut m = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: both textures belong to `device`; Map/Unmap are paired; the mapped memory is read within `RowPitch * (h * 3 / 2)`
    // bytes, which is the documented layout of an NV12 subresource (Y plane `h` rows, UV plane `h / 2` rows, same pitch).
    unsafe {
        ctx.CopyResource(&stg, tex);
        ctx.Map(&stg, 0, D3D11_MAP_READ, 0, Some(&mut m))
            .map_err(|e| format!("Map NV12: {e}"))?;
        let pitch = m.RowPitch as usize;
        let base = m.pData.cast::<u8>();
        let mut out = Vec::with_capacity((w * h * 3 / 2) as usize);
        for row in 0..(h as usize * 3 / 2) {
            out.extend_from_slice(std::slice::from_raw_parts(
                base.add(row * pitch),
                w as usize,
            ));
        }
        ctx.Unmap(&stg, 0);
        Ok(out)
    }
}
