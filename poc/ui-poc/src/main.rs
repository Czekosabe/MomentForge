//! `mf-ui` — UI performance proof of concept (Task 008, P01-H). EXPERIMENTAL; a measurement vehicle, NOT a product and NOT a design.
//!
//! egui/eframe 0.37.0 on wgpu. No capture, no encoder, no recording code is linked or started. Synthetic data only. Everything the UI thread does is
//! bounded and non-blocking: metadata/sort/filter operations are measured on the UI thread (they are the thing under test), thumbnails are loaded by
//! worker threads, the video is decoded and converted on a player thread (`video.rs`), and the UI only uploads the newest frame.
//!
//! Usage: `mf-ui [--bench lib,video,idle,stab] [--sizes 100,1000,...] [--out results.json] [--luid 0x..] [--ppp 1.0] [--media DIR] [--atlas FILE]
//!        [--scroll-secs S] [--play-secs S] [--idle-secs S] [--cache-mib M] [--seed N] [--video FILE]`
//! Without `--bench` it is an interactive window.

#![deny(unsafe_code)]

mod app;
mod data;
mod thumbs;
mod video;

use eframe::egui;
use std::path::PathBuf;

/// Command line.
#[derive(Debug, Clone)]
pub struct Args {
    /// Bench scenarios (empty = interactive).
    pub bench: Vec<String>,
    /// Library sizes.
    pub sizes: Vec<usize>,
    /// JSON output.
    pub out: Option<PathBuf>,
    /// Adapter LUID text for decoding and VRAM queries.
    pub luid: Option<String>,
    /// Pixels per point (DPI scale override; 0 = system).
    pub ppp: f32,
    /// Media directory (test files).
    pub media: PathBuf,
    /// Thumbnail atlas file.
    pub atlas: PathBuf,
    /// Seconds per scroll pass.
    pub scroll_secs: f32,
    /// Seconds of playback.
    pub play_secs: f32,
    /// Seconds per idle state.
    pub idle_secs: f32,
    /// Thumbnail cache limit (MiB).
    pub cache_mib: usize,
    /// Seed.
    pub seed: u64,
    /// Artificial delay per thumbnail read (ms; test of cancellation under slow storage).
    pub thumb_delay_ms: u64,
    /// Main video file name inside `media`.
    pub video: String,
}

fn parse_args() -> Args {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let get = |name: &str| {
        argv.iter()
            .position(|a| a == name)
            .and_then(|i| argv.get(i + 1))
            .cloned()
    };
    let list = |s: Option<String>| {
        s.map(|v| {
            v.split(',')
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
    };
    Args {
        bench: list(get("--bench")),
        sizes: list(get("--sizes"))
            .iter()
            .filter_map(|s| s.parse().ok())
            .collect::<Vec<usize>>()
            .into_iter()
            .collect::<Vec<_>>(),
        out: get("--out").map(PathBuf::from),
        luid: get("--luid"),
        ppp: get("--ppp").and_then(|v| v.parse().ok()).unwrap_or(0.0),
        media: PathBuf::from(get("--media").unwrap_or_else(|| "perf-results/task007/media".into())),
        atlas: PathBuf::from(
            get("--atlas").unwrap_or_else(|| "perf-results/task008/ui/thumb-atlas.rgba".into()),
        ),
        scroll_secs: get("--scroll-secs")
            .and_then(|v| v.parse().ok())
            .unwrap_or(8.0),
        play_secs: get("--play-secs")
            .and_then(|v| v.parse().ok())
            .unwrap_or(20.0),
        idle_secs: get("--idle-secs")
            .and_then(|v| v.parse().ok())
            .unwrap_or(10.0),
        cache_mib: get("--cache-mib")
            .and_then(|v| v.parse().ok())
            .unwrap_or(32),
        thumb_delay_ms: get("--thumb-delay-ms")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        seed: get("--seed")
            .and_then(|v| v.parse().ok())
            .unwrap_or(20_261_201),
        video: get("--video").unwrap_or_else(|| "main_h264_2a.mp4".into()),
    }
}

fn main() -> eframe::Result {
    let args = parse_args();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MomentForge — UI PoC (eksperyment, syntetyczne dane)")
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([640.0, 400.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "MomentForge UI PoC",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, args.clone())))),
    )
}
