//! `mf-library` — the MomentForge media library window (Phase 02-A). egui/eframe 0.37.0 on wgpu.
//!
//! Everything the UI thread does is bounded and non-blocking: queries (count, pages, facets) run on the query thread, scanning and every database
//! write run on the library thread, thumbnails are decoded by the thumbnail workers, a clip is decoded on the player thread; the UI thread only
//! draws what is already in memory and uploads at most a few textures per frame.
//!
//! Usage: `mf-library [--data-dir DIR | --portable | --library-dir DIR] [--add-folder PATH]... [--no-scan] [--bench full|scroll] [--out results.json] [--scroll-secs S] [--play-secs S]
//!        [--idle-secs S] [--thumb-mem-mib M] [--thumb-disk-mib M] [--ppp X] [--no-thumbs] [--scroll-passes N] [--no-audio]
//!        [--ui-review DIR] [--window-size WxH] [--ffmpeg-dir DIR] [--editor-selftest FILE]
//!        [--rec-ffmpeg FFMPEG.EXE] [--rec-worker MF-REC-WORKER.EXE] [--rec-out DIR] [--rec-scope own:<pid>:<created>[+...]|session] [--rec-event-log FILE]
//!        [--rec-seconds 1..300] [--rec-encoder nvenc|amf|openh264] [--rec-fps N]   (Task 034: the window picker, "Nagrywanie okna")
//!        [--ui-languages "pl-PL;en-US"|none|error:CODE]   (Task 037: replaces the reading of the Windows UI languages; tests and diagnostics)
//!        | --hotkey-probe   (Task 035: test tool of the global hotkeys in an own process; F13-F24 combinations only)
//!        | --io-probe FILE... [--out FILE]
//!        | --render-probe none|wgpu|empty [--backend default|dx12|vulkan|gl] [--idle-secs S] [--anim-secs S] [--out FILE]` (`--ui-review`: scripted review of this window with screenshots of the window only; use synthetic data)
//! Without `--bench` it is an interactive window. Data lives in `%LOCALAPPDATA%\MomentForge` (Known Folder) unless `--data-dir DIR` (structured
//! layout in DIR, used by tests), `--portable` (next to the executable) or the Phase 02-A flat `--library-dir DIR` is given; see `data_dirs`.

#![deny(unsafe_code)]

mod about;
mod app;
mod autosave;
mod data_dirs;
mod edit_project;
mod editor_script;
mod editor_ui;
mod explorer;
#[cfg(test)]
mod feature_access;
#[cfg(test)]
mod softrender;
// Task 056: fictional sources (windows, monitors, hotkey registrar, Explorer, folder dialog) - tests and the non-distributed evidence build only
mod export_ui;
#[cfg(test)]
mod fictional;
mod fswatch;
mod hotkey_probe;
mod hotkey_sys;
mod hotkey_ui;
mod hotkeys;
mod ioprobe;
mod language_ui;
mod memprofile;
mod org_ui;
mod png_out;
mod recorder_ui;
mod recovery_script;
mod renderprobe;
mod replay_backend;
mod replay_model;
#[cfg(test)]
mod replay_synth;
mod replay_ui;
mod replay_window;
mod rule_editor;
mod start_ui;
#[cfg(test)]
mod test_evidence;
mod theme;
mod thumbgen;
mod ui_language_sys;
mod ui_text;
mod video;
mod views_ui;
#[cfg(test)]
mod watch_e2e;
#[cfg(test)]
mod watch_r_e2e;
mod watcher;
mod winshell;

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
/// Number of open handles of this process per kernel object type (`MF_HANDLE_CENSUS=1` enables it in the memory points; it walks the handle
/// table, so it is never part of a timed section). Empty when not requested.
#[must_use]
pub fn handle_types(force: bool) -> std::collections::BTreeMap<String, usize> {
    if force || std::env::var_os("MF_HANDLE_CENSUS").is_some() {
        capture_poc::handles::by_type(&capture_poc::handles::census())
    } else {
        std::collections::BTreeMap::new()
    }
}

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
    /// Where the application keeps its data (database, thumbnail cache, ...), see `data_dirs`.
    pub dirs: data_dirs::DataDirs,
    /// Folders to add (or rescan) at start.
    pub add_folders: Vec<PathBuf>,
    /// Rescan nothing at start.
    pub no_scan: bool,
    /// Do not start the folder watcher (Task 017-U); the manual rescan stays available.
    pub no_watch: bool,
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
    /// Seek series benchmark (Task 020, SEEK-R02): targets in seconds, comma separated.
    pub seek_targets: Option<String>,
    /// `exact`, `preview` or `burst` (12 preview seeks back to back, then one exact seek).
    pub seek_kind: String,
    /// Repeats of the target list.
    pub seek_reps: usize,
    /// Texture (memory) cache limit for thumbnails in MiB.
    pub thumb_mem_mib: usize,
    /// Disk cache limit for thumbnails in MiB.
    pub thumb_disk_mib: u64,
    /// Do not decode thumbnails (placeholders only).
    pub no_thumbs: bool,
    /// Seed of the scripted fling.
    pub seed: u64,
    /// Number of scroll passes of `--bench scroll` (LIB-14R).
    pub scroll_passes: usize,
    /// Play without a sound device (silent wall-time output).
    pub no_audio: bool,
    /// UI review script: write screenshots of this window (synthetic data only) into this folder.
    pub ui_review: Option<PathBuf>,
    /// Initial inner size of the window in points (`--window-size WxH`), default 1360x820.
    pub window: (f32, f32),
    /// Folder with the pinned LGPL FFmpeg DLLs (`--ffmpeg-dir DIR` or `MF_FFMPEG_DIR`): enables the editor and the experimental HEVC playback.
    /// Never searched for automatically; without it those features say so instead of falling back to anything.
    pub ffmpeg_dir: Option<PathBuf>,
    /// `--editor-selftest FILE`: scripted check of the editor on a SYNTHETIC clip (see `editor_script`); the window closes itself.
    pub editor_selftest: Option<PathBuf>,
    /// `--selftest-ranges a0-b0,a1-b1` (seconds, key-frame aligned for an exact save): ranges of the self-test; default `1-3,6-8`.
    pub selftest_ranges: Option<String>,
    /// `--selftest-cycles N`: after the scripted run, open and close the editor N more times and judge the growth of handles and private memory.
    pub selftest_cycles: u32,
    /// `--selftest-shot`: also write a screenshot of the window next to the JSON (the PNG encoding costs one slow frame, so measurement runs omit it).
    pub selftest_shot: bool,
    /// Scripted recovery check (`make`, `check`, `discard`; Task 017-U).
    pub recovery_selftest: Option<String>,
    /// `--shot-dir DIR` (Task 023): a scenario script asks for a screenshot of this window by creating `DIR/<name>.req`; the answer is `DIR/<name>.png`.
    pub shot_dir: Option<PathBuf>,
    /// The synthetic clip of the recovery check.
    pub recovery_file: Option<PathBuf>,
    /// Expectation file written by `make` and read by `check`.
    pub recovery_expect: Option<PathBuf>,
    /// Expected state of the source in `check`.
    pub recovery_state: Option<String>,
    /// `late` or `early`: end `make` with `abort()` (own process crash).
    pub recovery_crash: Option<String>,
    /// Task 034: the window picker (`--rec-worker`, `--rec-ffmpeg`, `--rec-out`, `--rec-scope`, `--rec-event-log`, `--rec-seconds`, `--rec-encoder`, `--rec-fps`).
    pub recorder: recorder_ui::RecorderConfig,
    /// Task 037 (LOC-1, ADR 0069 §2): `--ui-languages "pl-PL;en-US" | none | error:<code>` - a documented test and diagnostic option that
    /// replaces the READING of the Windows preferred UI languages (nothing of the system is changed); without it Windows is read.
    pub ui_languages: Option<String>,
    /// Task 055: --screen start|library|recording opens that screen (without it the application opens on Start; the scripted runs below open on the Library).
    pub screen: Option<start_ui::Screen>,
}

fn resolve_dirs(argv: &[String]) -> data_dirs::DataDirs {
    let get = |name: &str| {
        argv.iter()
            .position(|a| a == name)
            .and_then(|i| argv.get(i + 1))
            .map(PathBuf::from)
    };
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf));
    data_dirs::DataDirs::resolve(
        get("--data-dir").as_deref(),
        get("--library-dir").as_deref(),
        argv.iter().any(|a| a == "--portable"),
        exe_dir.as_deref(),
        winshell::local_app_data,
    )
    .unwrap_or_else(|e| {
        eprintln!("mf-library: cannot determine the data folder: {e}");
        std::process::exit(2)
    })
}

fn parse_args() -> Args {
    parse_args_from(std::env::args().skip(1).collect())
}

/// The command line as a list (the real one, or one of a test that builds the application in memory).
fn parse_args_from(argv: Vec<String>) -> Args {
    let get = |name: &str| {
        argv.iter()
            .position(|a| a == name)
            .and_then(|i| argv.get(i + 1))
            .cloned()
    };
    let num = |name: &str| get(name).and_then(|v| v.parse::<f64>().ok());
    let dirs = resolve_dirs(&argv);
    let ffmpeg_dir = get("--ffmpeg-dir").map(PathBuf::from).or_else(|| {
        std::env::var_os("MF_FFMPEG_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    });
    Args {
        recorder: recorder_ui::config_from(&get, &dirs.root, ffmpeg_dir.as_deref()),
        dirs,
        add_folders: argv
            .iter()
            .enumerate()
            .filter(|(_, a)| *a == "--add-folder")
            .filter_map(|(i, _)| argv.get(i + 1))
            .map(PathBuf::from)
            .collect(),
        no_scan: argv.iter().any(|a| a == "--no-scan"),
        no_watch: argv.iter().any(|a| a == "--no-watch"),
        bench: get("--bench"),
        out: get("--out").map(PathBuf::from),
        ppp: num("--ppp").unwrap_or(0.0) as f32,
        scroll_secs: num("--scroll-secs").unwrap_or(8.0) as f32,
        play_secs: num("--play-secs").unwrap_or(8.0) as f32,
        idle_secs: num("--idle-secs").unwrap_or(10.0) as f32,
        seek_targets: get("--seek-targets"),
        seek_kind: get("--seek-kind").unwrap_or_else(|| "exact".into()),
        seek_reps: num("--seek-reps").map_or(1, |v| v as usize),
        thumb_mem_mib: num("--thumb-mem-mib").map_or(32, |v| v as usize),
        thumb_disk_mib: num("--thumb-disk-mib").map_or(256, |v| v as u64),
        no_thumbs: argv.iter().any(|a| a == "--no-thumbs"),
        seed: num("--seed").map_or(20_261_202, |v| v as u64),
        scroll_passes: num("--scroll-passes").map_or(4, |v| v as usize),
        no_audio: argv.iter().any(|a| a == "--no-audio"),
        ui_review: get("--ui-review").map(PathBuf::from),
        editor_selftest: get("--editor-selftest").map(PathBuf::from),
        selftest_ranges: get("--selftest-ranges"),
        selftest_cycles: num("--selftest-cycles").map_or(0, |v| v as u32),
        selftest_shot: argv.iter().any(|a| a == "--selftest-shot"),
        recovery_selftest: get("--recovery-selftest"),
        shot_dir: get("--shot-dir").map(PathBuf::from),
        recovery_file: get("--recovery-file").map(PathBuf::from),
        recovery_expect: get("--recovery-expect").map(PathBuf::from),
        recovery_state: get("--recovery-state"),
        recovery_crash: get("--recovery-crash"),
        ui_languages: get("--ui-languages"),
        screen: get("--screen").and_then(|s| start_ui::Screen::parse(&s)),
        ffmpeg_dir,
        window: get("--window-size")
            .and_then(|v| {
                let (w, h) = v.split_once('x')?;
                Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))
            })
            .map_or((1360.0, 820.0), |(w, h)| {
                (w.clamp(760.0, 7680.0), h.clamp(420.0, 4320.0))
            }),
    }
}

/// The official MomentForge icon for the window and the taskbar: the owner's icon symbol (`ikona momentforge.png`) scaled to 256x256 (straight-alpha RGBA, see `docs/BRANDING.md`
/// and `scripts/make-branding-icons.ps1`). The same icon is embedded in the executable by `build.rs`.
fn official_icon() -> egui::IconData {
    const RGBA: &[u8] = include_bytes!("../../../assets/branding/derived/window-icon-256.rgba");
    const SIDE: u32 = 256;
    debug_assert_eq!(RGBA.len(), (SIDE * SIDE * 4) as usize);
    egui::IconData {
        rgba: RGBA.to_vec(),
        width: SIDE,
        height: SIDE,
    }
}

fn main() -> eframe::Result {
    let _ = MAIN_START.set(Instant::now());
    // headless cost profile (Task 010): no window, see `memprofile`
    if let Some(mode) = std::env::args()
        .position(|a| a == "--memprofile")
        .and_then(|i| std::env::args().nth(i + 1))
    {
        std::process::exit(memprofile::run(&mode));
    }
    // test tool of the global hotkeys (Task 035): real registrations in an own process without a window, see `hotkey_probe`; it posts only to its
    // own registrar thread (L-260: no mode of this executable posts to a thread given from outside)
    if std::env::args().any(|a| a == "--hotkey-probe") {
        std::process::exit(hotkey_probe::run());
    }
    // read-volume probe of the thumbnail path (L-57), see `ioprobe`
    if std::env::args().any(|a| a == "--io-probe") {
        let argv: Vec<String> = std::env::args().skip(1).collect();
        std::process::exit(ioprobe::run(&argv));
    }
    // renderer cost probe (UI-R01): an empty window / headless wgpu / no renderer, see `renderprobe`
    if std::env::args().any(|a| a == "--render-probe") {
        let argv: Vec<String> = std::env::args().skip(1).collect();
        std::process::exit(renderprobe::run(&argv));
    }
    let args = parse_args();
    // memory point "process start": before the window and the renderer exist
    let at_start = app::MemPoint::capture("process_main_start");
    // the interface language (LOC-1): the saved setting and the Windows user UI language, read once before the window exists (its title)
    let source: Box<dyn localization::detect::UiLanguageSource> = match &args.ui_languages {
        Some(v) => Box::new(localization::detect::FixedUiLanguages::from_option(v)),
        None => Box::new(ui_language_sys::WindowsUiLanguages),
    };
    let language = language_ui::Language::new(&args.dirs.settings, source);
    localization::set_current(language.lang());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(localization::t("app.title"))
            .with_icon(official_icon())
            .with_inner_size([args.window.0, args.window.1])
            .with_min_inner_size([760.0, 420.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "MomentForge Library",
        options,
        Box::new(move |cc| {
            app::App::new(cc, args.clone(), at_start.clone(), language)
                .map(|a| Box::new(a) as Box<dyn eframe::App>)
        }),
    )
}
