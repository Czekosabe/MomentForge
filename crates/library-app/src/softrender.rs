//! A small CPU rasteriser for the application's OWN egui output (Task 056 evidence).
//!
//! It turns the tessellated meshes of one frame into an RGBA image without a window, a GPU, a screen capture or any system call: the pixels
//! come from what the application painted for fictional data, nothing else. It is an approximation of the GPU renderer (no multisampling, nearest
//! texture lookup, blending in gamma space like egui's own), so an image from here proves layout, text, contrast and state wording, NOT the
//! look of a separate DWM layer and not the exact anti-aliasing of the wgpu backend.
//!
//! Only compiled for the tests.

use eframe::egui::{self, Color32, epaint::Primitive};
use std::collections::HashMap;

#[derive(Default)]
pub struct Textures {
    images: HashMap<egui::TextureId, (usize, usize, Vec<Color32>)>,
}

impl Textures {
    /// The pixels of a texture as the application last set them (evidence tests: did the picture change).
    #[must_use]
    pub fn pixels(&self, id: egui::TextureId) -> Option<(usize, usize, &[Color32])> {
        self.images.get(&id).map(|(w, h, v)| (*w, *h, v.as_slice()))
    }

    /// Applies the texture changes of a frame (the font atlas, thumbnails, the logo).
    pub fn apply(&mut self, delta: &egui::TexturesDelta) {
        for (id, deltas) in &delta.set {
            for d in deltas {
                let egui::ImageData::Color(img) = &d.image;
                let [w, h] = img.size;
                match d.pos {
                    None => {
                        self.images.insert(*id, (w, h, img.pixels.clone()));
                    }
                    Some([x0, y0]) => {
                        if let Some((tw, _, px)) = self.images.get_mut(id) {
                            for y in 0..h {
                                let dst = (y0 + y) * *tw + x0;
                                px[dst..dst + w].copy_from_slice(&img.pixels[y * w..(y + 1) * w]);
                            }
                        }
                    }
                }
            }
        }
        for id in &delta.free {
            self.images.remove(id);
        }
    }
}

pub struct Image {
    pub w: usize,
    pub h: usize,
    /// RGBA, 8 bit, opaque.
    pub rgba: Vec<u8>,
}

fn blend(dst: &mut [u8], src: Color32) {
    // premultiplied sRGBA over an opaque background, in gamma space like egui
    let a = u32::from(src.a());
    let inv = 255 - a;
    for (i, s) in [src.r(), src.g(), src.b()].into_iter().enumerate() {
        let d = u32::from(dst[i]);
        dst[i] = (u32::from(s) + (d * inv + 127) / 255).min(255) as u8;
    }
    dst[3] = 255;
}

pub fn render(
    ctx: &egui::Context,
    shapes: Vec<egui::epaint::ClippedShape>,
    ppp: f32,
    size_points: egui::Vec2,
    textures: &Textures,
    background: Color32,
) -> Image {
    let w = (size_points.x * ppp).round() as usize;
    let h = (size_points.y * ppp).round() as usize;
    let mut rgba = vec![0u8; w * h * 4];
    for px in rgba.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&[background.r(), background.g(), background.b(), 255]);
    }
    for prim in ctx.tessellate(shapes, ppp) {
        let Primitive::Mesh(mesh) = prim.primitive else {
            continue;
        };
        let tex = textures.images.get(&mesh.texture_id);
        let clip = prim.clip_rect;
        let (cx0, cy0) = (
            (clip.min.x * ppp).floor().max(0.0) as i64,
            (clip.min.y * ppp).floor().max(0.0) as i64,
        );
        let (cx1, cy1) = (
            (clip.max.x * ppp).ceil().min(w as f32) as i64,
            (clip.max.y * ppp).ceil().min(h as f32) as i64,
        );
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v = [
                mesh.vertices[tri[0] as usize],
                mesh.vertices[tri[1] as usize],
                mesh.vertices[tri[2] as usize],
            ];
            let p: Vec<(f32, f32)> = v.iter().map(|v| (v.pos.x * ppp, v.pos.y * ppp)).collect();
            let area =
                (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[1].1 - p[0].1) * (p[2].0 - p[0].0);
            if area.abs() < 1e-6 {
                continue;
            }
            let minx = (p.iter().map(|q| q.0).fold(f32::MAX, f32::min).floor() as i64).max(cx0);
            let maxx = (p.iter().map(|q| q.0).fold(f32::MIN, f32::max).ceil() as i64).min(cx1);
            let miny = (p.iter().map(|q| q.1).fold(f32::MAX, f32::min).floor() as i64).max(cy0);
            let maxy = (p.iter().map(|q| q.1).fold(f32::MIN, f32::max).ceil() as i64).min(cy1);
            for y in miny..maxy {
                for x in minx..maxx {
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = ((p[1].0 - fx) * (p[2].1 - fy) - (p[1].1 - fy) * (p[2].0 - fx)) / area;
                    let w1 = ((p[2].0 - fx) * (p[0].1 - fy) - (p[2].1 - fy) * (p[0].0 - fx)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -0.0001 || w1 < -0.0001 || w2 < -0.0001 {
                        continue;
                    }
                    let mix = |f: fn(&Color32) -> u8| {
                        w0 * f32::from(f(&v[0].color))
                            + w1 * f32::from(f(&v[1].color))
                            + w2 * f32::from(f(&v[2].color))
                    };
                    let mut c = [
                        mix(Color32::r),
                        mix(Color32::g),
                        mix(Color32::b),
                        mix(Color32::a),
                    ];
                    if let Some((tw, th, px)) = tex {
                        let u = w0 * v[0].uv.x + w1 * v[1].uv.x + w2 * v[2].uv.x;
                        let t = w0 * v[0].uv.y + w1 * v[1].uv.y + w2 * v[2].uv.y;
                        let tx = ((u * *tw as f32) as usize).min(tw - 1);
                        let ty = ((t * *th as f32) as usize).min(th - 1);
                        let s = px[ty * tw + tx];
                        c[0] = c[0] * f32::from(s.r()) / 255.0;
                        c[1] = c[1] * f32::from(s.g()) / 255.0;
                        c[2] = c[2] * f32::from(s.b()) / 255.0;
                        c[3] = c[3] * f32::from(s.a()) / 255.0;
                    }
                    let src = Color32::from_rgba_premultiplied(
                        c[0].round().clamp(0.0, 255.0) as u8,
                        c[1].round().clamp(0.0, 255.0) as u8,
                        c[2].round().clamp(0.0, 255.0) as u8,
                        c[3].round().clamp(0.0, 255.0) as u8,
                    );
                    let i = (y as usize * w + x as usize) * 4;
                    blend(&mut rgba[i..i + 4], src);
                }
            }
        }
    }
    Image { w, h, rgba }
}

/// WCAG contrast ratio of two sRGB colours.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    fn lin(c: u8) -> f32 {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    fn lum(c: Color32) -> f32 {
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}
