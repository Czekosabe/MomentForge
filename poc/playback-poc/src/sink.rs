//! "Renderer" of the playback PoC: NO window and NO swap chain. A decoded NV12 GPU frame is converted to an off-screen BGRA render target by the
//! D3D11 video processor (the same GPU work a real renderer needs for display) and the immediate context is flushed. What this does NOT
//! measure: actual presentation on a display (compositor, vsync). That part is explicitly out of scope and reported as NOT RUN.
//!
//! `IdReader` reads the 256x16 frame-number strip of a decoded frame back to the CPU. It exists ONLY for the correctness checks of seek (which frame
//! was really decoded) and is never used in the normal playback path; the readback is a few hundred bytes, not a full frame.

#![allow(unsafe_code)] // D3D11 video-processor and staging-texture calls; SAFETY comments below (docs/UNSAFE_INVENTORY.md)

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
    D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM,
    D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D, ID3D11DeviceContext, ID3D11Texture2D, ID3D11VideoContext,
    ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorOutputView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::core::Interface;

use crate::media::Gpu;

/// NV12 -> BGRA presenter for one frame size.
#[derive(Debug)]
pub struct Presenter {
    vctx: ID3D11VideoContext,
    vdev: ID3D11VideoDevice,
    enumr: ID3D11VideoProcessorEnumerator,
    vp: ID3D11VideoProcessor,
    out_view: ID3D11VideoProcessorOutputView,
    target: ID3D11Texture2D,
    ctx: ID3D11DeviceContext,
    /// Output size (the video processor scales the decoded frame to it on the GPU).
    pub out_size: (u32, u32),
    format: DXGI_FORMAT,
    stage: Option<ID3D11Texture2D>,
    /// Frames converted.
    pub presented: u64,
    _live: crate::live::Guard,
}

impl Presenter {
    /// Creates the processor and the off-screen target for frames of `size`.
    pub fn new(gpu: &Gpu, size: (u32, u32), fps: (u32, u32)) -> Result<Self, String> {
        Self::new_scaled(gpu, size, fps, size, false)
    }

    /// Like `new`, but the target has the size `out` (the video processor scales on the GPU) and, with `rgba`, the format R8G8B8A8 instead of B8G8R8A8
    /// (what a UI toolkit expects, so that no CPU swizzle is needed). Task 008, P01-H.
    pub fn new_scaled(
        gpu: &Gpu,
        size: (u32, u32),
        fps: (u32, u32),
        out: (u32, u32),
        rgba: bool,
    ) -> Result<Self, String> {
        let format = if rgba {
            DXGI_FORMAT_R8G8B8A8_UNORM
        } else {
            DXGI_FORMAT_B8G8R8A8_UNORM
        };
        let vdev: ID3D11VideoDevice = gpu
            .device
            .cast()
            .map_err(|e| format!("ID3D11VideoDevice: {e}"))?;
        let vctx: ID3D11VideoContext = gpu
            .ctx
            .cast()
            .map_err(|e| format!("ID3D11VideoContext: {e}"))?;
        let rate = DXGI_RATIONAL {
            Numerator: fps.0.max(1),
            Denominator: fps.1.max(1),
        };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: size.0,
            InputHeight: size.1,
            OutputFrameRate: rate,
            OutputWidth: out.0,
            OutputHeight: out.1,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        // SAFETY: valid video device/descriptor; results are owned by the struct.
        let enumr = unsafe { vdev.CreateVideoProcessorEnumerator(&desc) }
            .map_err(|e| format!("CreateVideoProcessorEnumerator: {e}"))?;
        // SAFETY: valid enumerator; rate-conversion index 0 exists.
        let vp = unsafe { vdev.CreateVideoProcessor(&enumr, 0) }
            .map_err(|e| format!("CreateVideoProcessor: {e}"))?;
        let td = D3D11_TEXTURE2D_DESC {
            Width: out.0,
            Height: out.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut t = None;
        // SAFETY: valid device and descriptor; `t` is a live local.
        unsafe { gpu.device.CreateTexture2D(&td, None, Some(&mut t)) }
            .map_err(|e| format!("CreateTexture2D(BGRA target): {e}"))?;
        let target = t.ok_or("no target")?;
        let ov_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
            },
        };
        let mut ov = None;
        // SAFETY: valid video device, texture of the same device, enumerator, descriptor and out-pointer.
        unsafe { vdev.CreateVideoProcessorOutputView(&target, &enumr, &ov_desc, Some(&mut ov)) }
            .map_err(|e| format!("CreateVideoProcessorOutputView: {e}"))?;
        Ok(Self {
            vctx,
            vdev,
            enumr,
            vp,
            out_view: ov.ok_or("no output view")?,
            target,
            ctx: gpu.ctx.clone(),
            out_size: out,
            format,
            stage: None,
            presented: 0,
            _live: crate::live::Guard::new(&crate::live::PRESENTERS),
        })
    }

    /// Copies the converted frame into `buf` (tightly packed rows, `out_size.0 * 4` bytes per row) and returns `(width, height)`. This is a full
    /// GPU -> CPU readback of the OUTPUT-sized target (not of the decoded frame): its cost is what the window path pays when the UI toolkit cannot
    /// sample the D3D11 texture directly (Task 008, P01-H; measured there, never claimed to be free). Blocks until the GPU has finished the copy.
    pub fn read_back(&mut self, buf: &mut Vec<u8>) -> Result<(u32, u32), String> {
        let (w, h) = self.out_size;
        if self.stage.is_none() {
            let d = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: self.format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            };
            let mut t = None;
            // SAFETY: valid device (the context's device) and descriptor; `t` is a live local.
            unsafe {
                let dev = self
                    .ctx
                    .GetDevice()
                    .map_err(|e| format!("GetDevice: {e}"))?;
                dev.CreateTexture2D(&d, None, Some(&mut t))
                    .map_err(|e| format!("staging target: {e}"))?;
            }
            self.stage = t;
        }
        let stage = self.stage.as_ref().ok_or("no staging texture")?;
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        let row = w as usize * 4;
        buf.resize(row * h as usize, 0);
        // SAFETY: both textures belong to the same device and have the same size and format; Map/Unmap are paired; the mapped memory is read
        // within `RowPitch * h` bytes (the pitch is at least one row) and written into `buf`, which was resized to `row * h` bytes just above.
        unsafe {
            self.ctx.CopyResource(stage, &self.target);
            self.ctx
                .Map(stage, 0, D3D11_MAP_READ, 0, Some(&mut m))
                .map_err(|e| format!("Map(staging target): {e}"))?;
            let pitch = m.RowPitch as usize;
            let src = std::slice::from_raw_parts(m.pData.cast::<u8>(), pitch * h as usize);
            for y in 0..h as usize {
                buf[y * row..(y + 1) * row].copy_from_slice(&src[y * pitch..y * pitch + row]);
            }
            self.ctx.Unmap(stage, 0);
        }
        Ok((w, h))
    }

    /// Converts one decoder frame (`tex`, array slice `sub`) into the target and flushes the context.
    pub fn present(&mut self, tex: &ID3D11Texture2D, sub: u32) -> Result<(), String> {
        let iv_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: sub,
                },
            },
        };
        let mut iv = None;
        // SAFETY: valid video device; the decoder texture belongs to the same device; descriptor and out-pointer are locals.
        unsafe {
            self.vdev
                .CreateVideoProcessorInputView(tex, &self.enumr, &iv_desc, Some(&mut iv))
        }
        .map_err(|e| format!("CreateVideoProcessorInputView(decoder frame): {e}"))?;
        let stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: std::mem::ManuallyDrop::new(iv),
            ..Default::default()
        };
        // SAFETY: valid context/processor/view; the stream owns the input view for the call and it is released right after.
        let r = unsafe {
            self.vctx
                .VideoProcessorBlt(&self.vp, &self.out_view, 0, std::slice::from_ref(&stream))
        };
        drop(std::mem::ManuallyDrop::into_inner(stream.pInputSurface));
        r.map_err(|e| format!("VideoProcessorBlt: {e}"))?;
        // SAFETY: valid immediate context.
        unsafe { self.ctx.Flush() };
        self.presented += 1;
        Ok(())
    }
}

/// Reads the 16-bit frame number from the strip (test-only readback of 256x16 luma samples).
#[derive(Debug)]
pub struct IdReader {
    ctx: ID3D11DeviceContext,
    stage: ID3D11Texture2D,
}

impl IdReader {
    /// Staging texture for the strip.
    pub fn new(gpu: &Gpu) -> Result<Self, String> {
        let d = D3D11_TEXTURE2D_DESC {
            Width: 256,
            Height: 16,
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
        let mut t = None;
        // SAFETY: valid device and descriptor; `t` is a live local.
        unsafe { gpu.device.CreateTexture2D(&d, None, Some(&mut t)) }
            .map_err(|e| format!("staging NV12 strip: {e}"))?;
        Ok(Self {
            ctx: gpu.ctx.clone(),
            stage: t.ok_or("no staging texture")?,
        })
    }

    /// Frame number of the decoded frame, `None` when the strip cannot be read.
    pub fn read(&self, tex: &ID3D11Texture2D, sub: u32) -> Option<u32> {
        let b = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: 256,
            bottom: 16,
            back: 1,
        };
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: both textures belong to the same device; the box lies inside both; Map/Unmap are paired; the mapped memory is read
        // within `RowPitch * 16` bytes (the first 16 rows are the Y plane of the NV12 subresource).
        unsafe {
            self.ctx
                .CopySubresourceRegion(&self.stage, 0, 0, 0, 0, tex, sub, Some(&b));
            self.ctx
                .Map(&self.stage, 0, D3D11_MAP_READ, 0, Some(&mut m))
                .ok()?;
            let pitch = m.RowPitch as usize;
            let data = std::slice::from_raw_parts(m.pData.cast::<u8>(), pitch * 16);
            let mut id = 0u32;
            for i in 0..16usize {
                if data[8 * pitch + i * 16 + 8] > 125 {
                    id |= 1 << i;
                }
            }
            self.ctx.Unmap(&self.stage, 0);
            Some(id)
        }
    }
}

/// Diagnostic (leak isolation): creates and drops ONLY the video processor (`what = "vp"`), ONLY the BGRA target texture (`"texture"`) or only the
/// enumerator (`"enum"`).
pub fn probe_create(gpu: &Gpu, what: &str) -> Result<(), String> {
    let vdev: ID3D11VideoDevice = gpu
        .device
        .cast()
        .map_err(|e| format!("ID3D11VideoDevice: {e}"))?;
    let rate = DXGI_RATIONAL {
        Numerator: 60,
        Denominator: 1,
    };
    let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
        InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
        InputFrameRate: rate,
        InputWidth: 1920,
        InputHeight: 1080,
        OutputFrameRate: rate,
        OutputWidth: 1920,
        OutputHeight: 1080,
        Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
    };
    match what {
        "texture" => {
            let td = D3D11_TEXTURE2D_DESC {
                Width: 1920,
                Height: 1080,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let mut t = None;
            // SAFETY: valid device and descriptor; `t` is a live local.
            unsafe { gpu.device.CreateTexture2D(&td, None, Some(&mut t)) }
                .map_err(|e| format!("texture: {e}"))?;
        }
        "enum" | "vp" => {
            // SAFETY: valid video device/descriptor.
            let enumr = unsafe { vdev.CreateVideoProcessorEnumerator(&desc) }
                .map_err(|e| format!("enumerator: {e}"))?;
            if what == "vp" {
                // SAFETY: valid enumerator; rate-conversion index 0 exists.
                let _vp = unsafe { vdev.CreateVideoProcessor(&enumr, 0) }
                    .map_err(|e| format!("processor: {e}"))?;
            }
        }
        other => return Err(format!("unknown probe '{other}'")),
    }
    Ok(())
}
