//! Deterministic synthetic scenes for the P01-D encoding proof of concept (Task 006). EXPERIMENTAL.
//!
//! Two scenes rendered on the GPU by a pixel shader from the frame index only (no randomness, no clock):
//!
//! * [`Scene::Simple`] — large flat colour areas, three simple moving shapes, a flat panel and TWO STATIC periods
//!   (the image is frozen for 15 s and 20 s of the stream time);
//! * [`Scene::Dynamic`] — structured high-complexity content: scrolling fractal value noise, hard-edged moving sprites, a moving
//!   fine grid, palette cycling and a scene cut every 4 s. It is deliberately NOT white noise (not representative of a game).
//!
//! The same renderer is used by the windowed source (`mf-source --scene`) and by the headless feed (`mf-encode feed`), so the
//! encoder comparisons see identical content. Nothing here is part of a normal capture path.

#![allow(unsafe_code)] // D3DCompile + D3D11 object creation and draw calls; SAFETY comments below (docs/UNSAFE_INVENTORY.md)

use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::{D3D11_SRV_DIMENSION_UNKNOWN, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BUFFER_DESC, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT,
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView,
    ID3D11VertexShader,
};
use windows::core::PCSTR;

/// A deterministic scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    /// Low complexity, with static periods.
    Simple,
    /// High complexity, structured motion and scene cuts.
    Dynamic,
}

impl Scene {
    /// Parses `simple` / `dynamic`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "simple" => Some(Self::Simple),
            "dynamic" => Some(Self::Dynamic),
            _ => None,
        }
    }

    /// Stable name for reports.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Simple => "SIMPLE",
            Self::Dynamic => "DYNAMIC",
        }
    }
}

/// Stream seconds during which the SIMPLE scene is frozen (static image).
pub const SIMPLE_FREEZE: [(f64, f64); 2] = [(60.0, 75.0), (150.0, 170.0)];

/// Scene time in seconds for frame `frame` at `fps` (frozen periods do not advance the SIMPLE scene).
#[must_use]
pub fn scene_time(scene: Scene, frame: u64, fps: f64) -> f64 {
    let t = frame as f64 / fps;
    match scene {
        Scene::Dynamic => t,
        Scene::Simple => {
            let frozen: f64 = SIMPLE_FREEZE
                .iter()
                .map(|(a, b)| (t - a).clamp(0.0, b - a))
                .sum();
            t - frozen
        }
    }
}

const HLSL: &str = r#"
cbuffer C : register(b0) { float4 p; }   // x = scene time [s], y = unused, z = width, w = height
struct VSOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
VSOut vs_main(uint id : SV_VertexID) {
    VSOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
    o.uv = uv;
    return o;
}
float hash(float2 q) { return frac(sin(dot(q, float2(127.1, 311.7))) * 43758.5453); }
float vnoise(float2 q) {
    float2 i = floor(q), f = frac(q);
    float2 u = f * f * (3.0 - 2.0 * f);
    return lerp(lerp(hash(i), hash(i + float2(1, 0)), u.x), lerp(hash(i + float2(0, 1)), hash(i + float2(1, 1)), u.x), u.y);
}
float fbm(float2 q) { float a = 0.5, s = 0.0; for (int k = 0; k < 5; k++) { s += a * vnoise(q); q = q * 2.03 + 17.0; a *= 0.5; } return s; }
float3 palette(float x) { return 0.5 + 0.5 * cos(6.28318 * (x + float3(0.0, 0.33, 0.67))); }

float4 ps_simple(VSOut i) : SV_Target {
    float t = p.x;
    float2 px = i.uv * p.zw;
    float3 col = float3(0.10, 0.16, 0.28);
    if (px.x > 0.08 * p.z && px.x < 0.92 * p.z && px.y > 0.72 * p.w && px.y < 0.94 * p.w) col = float3(0.18, 0.20, 0.25);
    if (px.x > 0.08 * p.z && px.x < 0.08 * p.z + 6) col = float3(0.8, 0.8, 0.85);
    float2 c1 = float2((0.12 + 0.76 * frac(t * 0.045)) * p.z, 0.30 * p.w);
    if (length(px - c1) < 90.0) col = float3(0.95, 0.74, 0.18);
    float2 c2 = float2(0.5 * p.z, (0.18 + 0.30 * abs(frac(t * 0.07) * 2.0 - 1.0)) * p.w);
    if (abs(px.x - c2.x) < 70.0 && abs(px.y - c2.y) < 45.0) col = float3(0.85, 0.28, 0.30);
    float bx = (0.10 + 0.80 * abs(frac(t * 0.03 + 0.4) * 2.0 - 1.0)) * p.z;
    if (abs(px.x - bx) < 14.0 && px.y > 0.60 * p.w && px.y < 0.68 * p.w) col = float3(0.30, 0.80, 0.50);
    return float4(col, 1);
}

float4 ps_dynamic(VSOut i) : SV_Target {
    float t = p.x;
    float2 px = i.uv * p.zw;
    float cut = floor(t / 4.0);
    float lt = t - cut * 4.0;
    float2 q = px * 0.006 + float2(t * 0.9 + cut * 13.7, -t * 0.4 + cut * 5.1);
    float n = fbm(q);
    float3 col = palette(n * 1.4 + cut * 0.17 + t * 0.05) * (0.55 + 0.45 * fbm(q * 3.0 + 9.0));
    // fine moving grid with hard edges
    float2 g = floor((px + float2(t * 70.0, t * 45.0)) / 18.0);
    if (fmod(g.x + g.y, 2.0) < 1.0 && n > 0.5) col *= 0.72;
    // diagonal stripes
    float st = frac((px.x + px.y) / 40.0 - t * 0.8);
    if (st < 0.08) col = lerp(col, float3(1, 1, 1), 0.5);
    // hard-edged sprites
    for (int k = 0; k < 40; k++) {
        float fk = (float)k + cut * 61.0;
        float2 c = float2(hash(float2(fk, 1.3)), hash(float2(fk, 7.9))) * p.zw;
        float2 v = (float2(hash(float2(fk, 3.7)), hash(float2(fk, 5.1))) - 0.5) * 520.0;
        float2 pos = c + v * lt;
        pos = abs(fmod(pos + p.zw * 4.0, p.zw * 2.0) - p.zw);
        float r = 14.0 + 40.0 * hash(float2(fk, 9.3));
        float d = length(px - pos);
        if (d < r) col = (d > r - 3.0) ? float3(0, 0, 0) : palette(hash(float2(fk, 2.2)) + t * 0.1);
    }
    return float4(col, 1);
}
"#;

fn compile(src: &str, entry: &str, target: &str) -> Result<ID3DBlob, String> {
    let mut code: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    // SAFETY: `src`, `entry` and `target` outlive the call; the entry/target strings are NUL-terminated by `nul`; the two
    // out-pointers are live locals.
    let r = unsafe {
        let e = nul(entry);
        let tg = nul(target);
        D3DCompile(
            src.as_ptr().cast(),
            src.len(),
            None,
            None,
            None,
            PCSTR(e.as_ptr()),
            PCSTR(tg.as_ptr()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut err),
        )
    };
    if let Err(e) = r {
        let msg = err.map_or_else(String::new, |b| {
            // SAFETY: the blob holds `GetBufferSize` bytes at `GetBufferPointer`.
            let s = unsafe {
                std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())
            };
            String::from_utf8_lossy(s).into_owned()
        });
        return Err(format!("D3DCompile({entry}): {e}: {msg}"));
    }
    code.ok_or_else(|| "D3DCompile returned no code".to_string())
}

fn nul(s: &str) -> Vec<u8> {
    let mut v = s.as_bytes().to_vec();
    v.push(0);
    v
}

/// GPU renderer of the deterministic scenes.
#[derive(Debug)]
pub struct SceneRenderer {
    vs: ID3D11VertexShader,
    ps_simple: ID3D11PixelShader,
    ps_dynamic: ID3D11PixelShader,
    cb: ID3D11Buffer,
}

impl SceneRenderer {
    /// Compiles the shaders and creates the constant buffer on `device`.
    pub fn new(device: &ID3D11Device) -> Result<Self, String> {
        let vs_blob = compile(HLSL, "vs_main", "vs_5_0")?;
        let ps_s = compile(HLSL, "ps_simple", "ps_5_0")?;
        let ps_d = compile(HLSL, "ps_dynamic", "ps_5_0")?;
        let bytes = |b: &ID3DBlob| {
            // SAFETY: the blob owns `GetBufferSize` bytes at `GetBufferPointer` for its lifetime.
            unsafe {
                std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())
            }
            .to_vec()
        };
        let mut vs = None;
        let mut pss = None;
        let mut psd = None;
        // SAFETY: valid device; the byte slices are compiled shader bytecode that outlives each call; out-params are locals.
        unsafe {
            device
                .CreateVertexShader(&bytes(&vs_blob), None, Some(&mut vs))
                .map_err(|e| format!("CreateVertexShader: {e}"))?;
            device
                .CreatePixelShader(&bytes(&ps_s), None, Some(&mut pss))
                .map_err(|e| format!("CreatePixelShader(simple): {e}"))?;
            device
                .CreatePixelShader(&bytes(&ps_d), None, Some(&mut psd))
                .map_err(|e| format!("CreatePixelShader(dynamic): {e}"))?;
        }
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: 16,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        let mut cb = None;
        // SAFETY: valid device and descriptor; `cb` is a live local.
        unsafe { device.CreateBuffer(&desc, None, Some(&mut cb)) }
            .map_err(|e| format!("CreateBuffer: {e}"))?;
        let _ = D3D11_SRV_DIMENSION_UNKNOWN;
        Ok(Self {
            vs: vs.ok_or("no vertex shader")?,
            ps_simple: pss.ok_or("no pixel shader")?,
            ps_dynamic: psd.ok_or("no pixel shader")?,
            cb: cb.ok_or("no constant buffer")?,
        })
    }

    /// Draws `scene` at scene time `t_s` into `rtv` (size `w` x `h`).
    pub fn render(
        &self,
        ctx: &ID3D11DeviceContext,
        rtv: &ID3D11RenderTargetView,
        w: u32,
        h: u32,
        scene: Scene,
        t_s: f64,
    ) {
        let data: [f32; 4] = [t_s as f32, 0.0, w as f32, h as f32];
        let vp = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: w as f32,
            Height: h as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        // SAFETY: valid context and objects created on the same device; `data` is 16 bytes as the buffer requires; the
        // immediate context is used by the calling thread only.
        unsafe {
            ctx.UpdateSubresource(&self.cb, 0, None, data.as_ptr().cast(), 0, 0);
            ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetPrimitiveTopology(
                windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
            );
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(
                match scene {
                    Scene::Simple => &self.ps_simple,
                    Scene::Dynamic => &self.ps_dynamic,
                },
                None,
            );
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            ctx.Draw(3, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_names_round_trip() {
        assert_eq!(Scene::parse("simple"), Some(Scene::Simple));
        assert_eq!(Scene::parse("dynamic"), Some(Scene::Dynamic));
        assert_eq!(Scene::parse("noise"), None);
        assert_eq!(Scene::Simple.name(), "SIMPLE");
    }

    #[test]
    fn simple_scene_freezes_exactly_during_the_static_periods() {
        let fps = 60.0;
        // before the first freeze the scene time equals the stream time
        assert!((scene_time(Scene::Simple, 30 * 60, fps) - 30.0).abs() < 1e-9);
        // inside the freeze (60..75 s) the scene time stays at 60 s
        for s in [60.0, 61.0, 74.9] {
            let f = (s * fps) as u64;
            assert!(
                (scene_time(Scene::Simple, f, fps) - 60.0).abs() < 1e-6,
                "{s}"
            );
        }
        // after it the scene resumes from 60 s (15 s were skipped)
        assert!((scene_time(Scene::Simple, 90 * 60, fps) - 75.0).abs() < 1e-9);
        // after both freezes 35 s have been removed
        assert!((scene_time(Scene::Simple, 200 * 60, fps) - 165.0).abs() < 1e-9);
        // the dynamic scene never freezes and scene time is monotonic
        assert!((scene_time(Scene::Dynamic, 123, fps) - 123.0 / fps).abs() < 1e-12);
        let mut last = -1.0;
        for f in (0..14_400).step_by(37) {
            let t = scene_time(Scene::Simple, f, fps);
            assert!(t >= last);
            last = t;
        }
    }
}
