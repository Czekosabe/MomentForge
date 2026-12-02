//! Thumbnail generator of the library window: one representative frame (about 1 s into the clip, or the first frame of a shorter clip) decoded by
//! the limited H.264 player, scaled on the GPU, letterboxed into a fixed 160x90 RGB tile. Runs on the thumbnail service's worker threads; each
//! worker lazily creates its own D3D11 device on first use (so a library that shows only cached thumbnails never creates one).
//!
//! Gate before the backend (L-41, hostile files): the pure-std container probe refuses damaged files and non-H.264 codecs; only then does
//! Media Foundation see the file. Decoding is bounded by a time limit; a clip that does not produce a frame yields an error → placeholder.

use library::thumbs::{Thumb, ThumbGenerator};
use media_core::probe::{ProbeLimits, probe_file};
use playback_poc::clock::HNS_PER_S;
use playback_poc::media::Gpu;
use playback_poc::player::{Event, VideoPlayer, new_clock};
use std::cell::RefCell;
use std::path::Path;
use std::time::{Duration, Instant};

thread_local! {
    static GPU: RefCell<Option<Result<Gpu, String>>> = const { RefCell::new(None) };
}

/// Time allowed for decoding one thumbnail.
const FRAME_TIMEOUT: Duration = Duration::from_secs(6);

/// The generator.
#[derive(Debug, Default)]
pub struct MfThumbGenerator;

fn fit(src: (u32, u32), max: (u32, u32)) -> (u32, u32) {
    let s = (f64::from(max.0) / f64::from(src.0.max(1)))
        .min(f64::from(max.1) / f64::from(src.1.max(1)));
    let even = |v: f64| (((v * s) as u32).max(2)) & !1;
    (
        even(f64::from(src.0)).min(max.0),
        even(f64::from(src.1)).min(max.1),
    )
}

/// Copies an RGBA picture centred into a `tile.0 x tile.1` RGB tile (dark letterbox).
fn compose(rgba: &[u8], size: (u32, u32), tile: (u32, u32)) -> Vec<u8> {
    let (tw, th) = (tile.0 as usize, tile.1 as usize);
    let mut out = vec![18u8; tw * th * 3];
    let (w, h) = (size.0 as usize, size.1 as usize);
    let (ox, oy) = (tw.saturating_sub(w) / 2, th.saturating_sub(h) / 2);
    for y in 0..h.min(th) {
        for x in 0..w.min(tw) {
            let s = (y * w + x) * 4;
            let d = ((oy + y) * tw + ox + x) * 3;
            if let (Some(px), Some(dst)) = (rgba.get(s..s + 3), out.get_mut(d..d + 3)) {
                dst.copy_from_slice(px);
            }
        }
    }
    out
}

impl ThumbGenerator for MfThumbGenerator {
    fn idle(&self) {
        // release this worker's D3D11 device, DXGI manager and (through them) the driver's decoder pools; the next request creates them again
        GPU.with(|cell| {
            if let Some(Ok(gpu)) = cell.borrow_mut().take() {
                gpu.flush_and_clear();
            }
        });
    }

    fn generate(&self, path: &Path, max: (u32, u32)) -> Result<Thumb, String> {
        let p = path.to_str().ok_or("ścieżka nie jest poprawnym Unicode")?;
        let meta = probe_file(path, &ProbeLimits::default(), None)
            .map_err(|e| format!("kontrola kontenera: {e}"))?;
        let video = meta.video.as_ref().ok_or("brak ścieżki wideo")?;
        if video.codec != "h264" {
            return Err(format!(
                "kodek {} nie jest dekodowany przez ograniczony backend",
                video.codec
            ));
        }
        let src = (video.width.unwrap_or(1920), video.height.unwrap_or(1080));
        let out = fit(src, max);
        let seek_hns = if meta.duration_ms.is_some_and(|d| d > 1500) {
            HNS_PER_S
        } else {
            0
        };
        GPU.with(|cell| {
            let mut slot = cell.borrow_mut();
            let gpu = slot
                .get_or_insert_with(|| Gpu::new(None))
                .as_ref()
                .map_err(Clone::clone)?;
            render(p, gpu, out, max, seek_hns)
        })
    }
}

/// Decodes one frame of `p` on `gpu` and composes the tile.
fn render(
    p: &str,
    gpu: &Gpu,
    out: (u32, u32),
    max: (u32, u32),
    seek_hns: i64,
) -> Result<Thumb, String> {
    let clock = new_clock(0);
    let mut player = VideoPlayer::open_scaled(p, gpu, true, false, clock, Some(out), true)?;
    player.seek(seek_hns, false);
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let mut buf = Vec::new();
    loop {
        if Instant::now() > deadline {
            return Err("limit czasu dekodowania miniatury".into());
        }
        match player.step(Duration::from_millis(50), false)? {
            Event::Presented { .. } => break,
            Event::EndOfStream => return Err("brak klatki do miniatury".into()),
            _ => {}
        }
    }
    let (w, h) = player.read_back(&mut buf)?;
    drop(player);
    crate::sample_vram(gpu);
    Ok(Thumb {
        w: max.0,
        h: max.1,
        rgb: compose(&buf, (w, h), max),
    })
}

#[cfg(test)]
mod tests {
    use super::{compose, fit};

    #[test]
    fn letterbox_keeps_the_tile_size_and_centres_the_picture() {
        assert_eq!(fit((1920, 1080), (160, 90)), (160, 90));
        assert_eq!(fit((1080, 1920), (160, 90)), (50, 90)); // 50.6 rounded down to even
        let rgba = vec![200u8; 50 * 90 * 4];
        let t = compose(&rgba, (50, 90), (160, 90));
        assert_eq!(t.len(), 160 * 90 * 3);
        assert_eq!(&t[0..3], &[18, 18, 18], "bar on the left");
        let mid = (45 * 160 + 80) * 3;
        assert_eq!(&t[mid..mid + 3], &[200, 200, 200], "picture in the middle");
    }
}
