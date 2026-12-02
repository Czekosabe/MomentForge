//! `mf-library` — the MomentForge media library window (Phase 02-A). egui/eframe 0.37.0 on wgpu.
//!
//! Everything the UI thread does is bounded and non-blocking: queries (count, pages, facets) run on the query thread, scanning and every database
//! write run on the library thread, thumbnails are decoded by the thumbnail workers, a clip is decoded on the player thread; the UI thread only
//! draws what is already in memory and uploads at most a few textures per frame.
//!
//! Usage: `mf-library [--library-dir DIR] [--add-folder PATH]... [--no-scan] [--bench full] [--out results.json] [--scroll-secs S] [--play-secs S]
//!        [--idle-secs S] [--thumb-mem-mib M] [--thumb-disk-mib M] [--ppp X] [--no-thumbs]`
//! Without `--bench` it is an interactive window. Data lives in `--library-dir` (default `./library-data`, git-ignored); the production location
//! (`%LOCALAPPDATA%`) is an open decision.

#![deny(unsafe_code)]

mod app;
mod thumbgen;
mod video;

use eframe::egui;
use playback_poc::media::Gpu;
use playback_poc::sysinfo;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Process-wide GPU memory as last sampled by a thread that owns a D3D11 device (0 = never sampled).
pub static VRAM_DEDICATED: AtomicU64 = AtomicU64::new(0);
/// Shared GPU memory, same rules.
pub static VRAM_SHARED: AtomicU64 = AtomicU64::new(0);
/// Start of `main` (close to process start); first-page time is measured from here.
pub static MAIN_START: OnceLock<Instant> = OnceLock::new();

/// Records the process-wide video memory usage seen through `gpu`'s adapter.
pub fn sample_vram(gpu: &Gpu) {
    if let Some((ded, shared)) = gpu.dxgi_adapter().and_then(|a| sysinfo::gpu_memory(&a)) {
        VRAM_DEDICATED.store(ded, Ordering::Relaxed);
        VRAM_SHARED.store(shared, Ordering::Relaxed);
    }
}

/// Command line.
#[derive(Debug, Clone)]
pub struct Args {
    /// Directory with `library.db` and `thumbs/`.
    pub library_dir: PathBuf,
    /// Folders to add (or rescan) at start.
    pub add_folders: Vec<PathBuf>,
    /// Rescan nothing at start.
    pub no_scan: bool,
    /// Benchmark script (`full`); empty = interactive.
    pub bench: Option<String>,
    /// JSON output of the benchmark.
    pub out: Option<PathBuf>,
    /// Pixels per point override (0 = system).
    pub ppp: f32,
    /// Seconds per scroll pass.
    pub scroll_secs: f32,
    /// Seconds of playback.
    pub play_secs: f32,
    /// Seconds of the idle phase.
    pub idle_secs: f32,
    /// Texture (memory) cache limit for thumbnails in MiB.
    pub thumb_mem_mib: usize,
    /// Disk cache limit for thumbnails in MiB.
    pub thumb_disk_mib: u64,
    /// Do not decode thumbnails (placeholders only).
    pub no_thumbs: bool,
    /// Seed of the scripted fling.
    pub seed: u64,
}

fn parse_args() -> Args {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let get = |name: &str| {
        argv.iter()
            .position(|a| a == name)
            .and_then(|i| argv.get(i + 1))
            .cloned()
    };
    let num = |name: &str| get(name).and_then(|v| v.parse::<f64>().ok());
    Args {
        library_dir: PathBuf::from(get("--library-dir").unwrap_or_else(|| "library-data".into())),
        add_folders: argv
            .iter()
            .enumerate()
            .filter(|(_, a)| *a == "--add-folder")
            .filter_map(|(i, _)| argv.get(i + 1))
            .map(PathBuf::from)
            .collect(),
        no_scan: argv.iter().any(|a| a == "--no-scan"),
        bench: get("--bench"),
        out: get("--out").map(PathBuf::from),
        ppp: num("--ppp").unwrap_or(0.0) as f32,
        scroll_secs: num("--scroll-secs").unwrap_or(8.0) as f32,
        play_secs: num("--play-secs").unwrap_or(8.0) as f32,
        idle_secs: num("--idle-secs").unwrap_or(10.0) as f32,
        thumb_mem_mib: num("--thumb-mem-mib").map_or(32, |v| v as usize),
        thumb_disk_mib: num("--thumb-disk-mib").map_or(256, |v| v as u64),
        no_thumbs: argv.iter().any(|a| a == "--no-thumbs"),
        seed: num("--seed").map_or(20_261_202, |v| v as u64),
    }
}

fn main() -> eframe::Result {
    let _ = MAIN_START.set(Instant::now());
    let args = parse_args();
    // memory point "process start": before the window and the renderer exist
    let at_start = app::MemPoint::capture("process_main_start");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MomentForge — Biblioteka (Faza 02-A)")
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([760.0, 420.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "MomentForge Library",
        options,
        Box::new(move |cc| {
            app::App::new(cc, args.clone(), at_start.clone())
                .map(|a| Box::new(a) as Box<dyn eframe::App>)
        }),
    )
}
