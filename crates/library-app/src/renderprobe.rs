//! Renderer cost probe (UI-R01, Task 011): what does the egui/wgpu window itself cost, separated from the library, the thumbnails and the player?
//!
//! `mf-library --render-probe MODE [--backend default|dx12|vulkan|gl] [--idle-secs S] [--anim-secs S] [--window-size WxH] [--out FILE]`
//!
//! * `none`  — no window, no renderer: process baseline, then a D3D11 device only (what the library's player thread creates anyway).
//! * `wgpu`  — headless wgpu: instance, adapter and device of the chosen backend, no surface, no window.
//! * `empty` — an empty eframe window (one label, a few rectangles): window + surface + swap chain + egui renderer, idle at 2 Hz, then
//!   continuous repaint; frame intervals are recorded in the second phase.
//!
//! The backends compiled into the pinned wgpu 30.0.2 (default features of `egui-wgpu`) are DX12, Vulkan and GL on Windows; this probe only
//! selects among them at run time, so no feature flag and no dependency changes. Every stage prints the process counters (private bytes,
//! working set, handles, DXGI video memory of the process, CPU time). The pixels of a screenshot of the window (this window only) are hashed so
//! that "displays the same" can be compared between backends without looking at the image.

use eframe::egui;
use mf_harness::json::Json;
use mf_harness::win::ProcessProbe;
use playback_poc::media::Gpu;
use playback_poc::sysinfo;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

const MIB: f64 = 1_048_576.0;

#[derive(Debug, Clone)]
struct Stage {
    name: String,
    t_s: f64,
    private_mib: f64,
    working_set_mib: f64,
    handles: u32,
    vram_dedicated_mib: Option<f64>,
    vram_shared_mib: Option<f64>,
    cpu_ms: Option<f64>,
    note: String,
    /// Handles by kernel object type at this stage.
    types: std::collections::BTreeMap<String, usize>,
}

/// Collected stages plus the open probe of this process.
struct Recorder {
    t0: Instant,
    probe: Option<ProcessProbe>,
    stages: Vec<Stage>,
}

impl Recorder {
    fn new() -> Self {
        Self {
            t0: Instant::now(),
            probe: ProcessProbe::open(std::process::id()).ok(),
            stages: Vec::new(),
        }
    }

    fn mark(&mut self, name: &str, note: impl Into<String>) {
        let ded = crate::VRAM_DEDICATED.load(Ordering::Relaxed);
        let sh = crate::VRAM_SHARED.load(Ordering::Relaxed);
        let cpu_ms = self
            .probe
            .as_ref()
            .and_then(|p| p.sample().ok())
            .and_then(|m| m.cpu_time_ms);
        let s = Stage {
            name: name.to_string(),
            t_s: self.t0.elapsed().as_secs_f64(),
            private_mib: sysinfo::private_bytes() as f64 / MIB,
            working_set_mib: sysinfo::working_set() as f64 / MIB,
            handles: sysinfo::handles(),
            vram_dedicated_mib: (ded + sh > 0).then(|| ded as f64 / MIB),
            vram_shared_mib: (ded + sh > 0).then(|| sh as f64 / MIB),
            cpu_ms,
            note: note.into(),
            types: crate::handle_types(true),
        };
        println!(
            "STAGE {:<26} t={:>6.2}s private={:>7.1} MiB ws={:>7.1} MiB handles={:>4} cpu={} {}",
            s.name,
            s.t_s,
            s.private_mib,
            s.working_set_mib,
            s.handles,
            s.cpu_ms.map_or("n/a".into(), |c| format!("{c:.0} ms")),
            s.note
        );
        self.stages.push(s);
    }

    fn json(&self) -> Json {
        Json::Arr(
            self.stages
                .iter()
                .map(|s| {
                    Json::obj([
                        ("stage", Json::str(&s.name)),
                        ("t_s", Json::Num(s.t_s)),
                        ("private_mib", Json::Num(s.private_mib)),
                        ("working_set_mib", Json::Num(s.working_set_mib)),
                        ("handles", Json::UInt(u64::from(s.handles))),
                        ("vram_dedicated_mib", Json::opt(s.vram_dedicated_mib)),
                        ("vram_shared_mib", Json::opt(s.vram_shared_mib)),
                        ("cpu_ms", Json::opt(s.cpu_ms)),
                        ("note", Json::str(&s.note)),
                        (
                            "handles_by_type",
                            Json::Obj(
                                s.types
                                    .iter()
                                    .map(|(k, v)| (k.clone(), Json::UInt(*v as u64)))
                                    .collect(),
                            ),
                        ),
                    ])
                })
                .collect(),
        )
    }
}

/// Parsed options of the probe.
#[derive(Debug, Clone)]
struct Opts {
    mode: String,
    backend: String,
    /// `high` (egui default) or `low`: which adapter wgpu prefers when several exist.
    power: String,
    idle_secs: f64,
    anim_secs: f64,
    window: (f32, f32),
    out: Option<PathBuf>,
}

fn parse(argv: &[String]) -> Opts {
    let get = |n: &str| {
        argv.iter()
            .position(|a| a == n)
            .and_then(|i| argv.get(i + 1))
            .cloned()
    };
    let num = |n: &str, d: f64| get(n).and_then(|v| v.parse::<f64>().ok()).unwrap_or(d);
    Opts {
        mode: get("--render-probe").unwrap_or_else(|| "empty".into()),
        backend: get("--backend").unwrap_or_else(|| "default".into()),
        power: get("--power").unwrap_or_else(|| "high".into()),
        idle_secs: num("--idle-secs", 5.0),
        anim_secs: num("--anim-secs", 5.0),
        window: get("--window-size")
            .and_then(|v| {
                let (w, h) = v.split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            })
            .unwrap_or((1360.0, 820.0)),
        out: get("--out").map(PathBuf::from),
    }
}

fn backends_of(name: &str) -> Option<eframe::wgpu::Backends> {
    use eframe::wgpu::Backends;
    match name {
        "default" => None,
        "dx12" => Some(Backends::DX12),
        "vulkan" => Some(Backends::VULKAN),
        "gl" => Some(Backends::GL),
        other => {
            eprintln!("render-probe: unknown backend '{other}' (default|dx12|vulkan|gl)");
            std::process::exit(2)
        }
    }
}

fn setup_for(o: &Opts) -> eframe::egui_wgpu::WgpuSetupCreateNew {
    let mut s = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    if let Some(b) = backends_of(&o.backend) {
        s.instance_descriptor.backends = b;
    }
    s.power_preference = match o.power.as_str() {
        "low" => eframe::wgpu::PowerPreference::LowPower,
        _ => eframe::wgpu::PowerPreference::HighPerformance,
    };
    s
}

/// Minimal executor: the wgpu futures used here complete without an external reactor.
fn block_on<F: Future>(f: F) -> F::Output {
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut f = std::pin::pin!(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::park_timeout(Duration::from_millis(5));
    }
}

/// A thread that owns a D3D11 device (as the library's player thread does) and refreshes the DXGI video-memory counters of this process every
/// 100 ms. The window thread must not create it: the device initialises COM as multithreaded, winit needs apartment-threaded OLE.
struct GpuThread {
    stop: Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    created: bool,
}

impl GpuThread {
    fn start() -> Self {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let s2 = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("probe-d3d11".into())
            .spawn(move || {
                let gpu = Gpu::new(None).ok();
                let _ = tx.send(gpu.is_some());
                while !s2.load(Ordering::Acquire) {
                    if let Some(g) = &gpu {
                        crate::sample_vram(g);
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            })
            .ok();
        let created = rx.recv_timeout(Duration::from_secs(10)).unwrap_or(false);
        Self {
            stop,
            handle,
            created,
        }
    }

    /// Lets the sampler run once more so that the next stage sees fresh video-memory numbers.
    fn settle() {
        std::thread::sleep(Duration::from_millis(250));
    }
}

impl Drop for GpuThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn fnv(data: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn write_out(o: &Opts, extra: Vec<(&str, Json)>, rec: &Recorder) {
    let mut fields: Vec<(String, Json)> = vec![
        ("mode".into(), Json::str(&o.mode)),
        ("backend_requested".into(), Json::str(&o.backend)),
        ("power_preference".into(), Json::str(&o.power)),
        ("pid".into(), Json::UInt(u64::from(std::process::id()))),
    ];
    fields.extend(extra.into_iter().map(|(k, v)| (k.to_string(), v)));
    fields.push(("stages".into(), rec.json()));
    let text = Json::Obj(fields).pretty();
    match &o.out {
        Some(p) => {
            if let Err(e) = std::fs::write(p, &text) {
                eprintln!("render-probe: cannot write {}: {e}", p.display());
            }
        }
        None => println!("{text}"),
    }
}

/// Entry point; returns the process exit code.
pub fn run(argv: &[String]) -> i32 {
    let o = parse(argv);
    let mut rec = Recorder::new();
    rec.mark("process_start", "no window, no renderer");
    // a D3D11 device (on its own thread) gives the DXGI per-process video memory counters; the player thread creates one anyway
    let gpu = GpuThread::start();
    GpuThread::settle();
    rec.mark(
        "d3d11_device",
        if gpu.created {
            "device created (own thread)"
        } else {
            "no D3D11 device"
        },
    );
    match o.mode.as_str() {
        "none" => {
            std::thread::sleep(Duration::from_secs(1));
            rec.mark("after_1s", "");
            write_out(&o, vec![], &rec);
            0
        }
        "wgpu" => {
            let setup = setup_for(&o);
            let instance = eframe::wgpu::Instance::new(setup.instance_descriptor);
            rec.mark("wgpu_instance", "");
            let adapter = block_on(instance.request_adapter(
                &eframe::wgpu::RequestAdapterOptions {
                    power_preference: setup.power_preference,
                    ..Default::default()
                },
            ));
            let Ok(adapter) = adapter else {
                rec.mark("wgpu_adapter", "BLOCKED: no adapter for this backend");
                write_out(&o, vec![("status", Json::str("BLOCKED: no adapter"))], &rec);
                return 3;
            };
            let info = adapter.get_info();
            GpuThread::settle();
            rec.mark(
                "wgpu_adapter",
                format!("{:?} / {}", info.backend, info.name),
            );
            let dev = block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)));
            GpuThread::settle();
            match dev {
                Ok((_device, _queue)) => {
                    rec.mark("wgpu_device", "device and queue created");
                    std::thread::sleep(Duration::from_secs(1));
                    rec.mark("after_1s", "");
                    write_out(
                        &o,
                        vec![
                            ("adapter_name", Json::str(info.name)),
                            ("adapter_backend", Json::str(format!("{:?}", info.backend))),
                            ("driver", Json::str(info.driver)),
                            ("driver_info", Json::str(info.driver_info)),
                        ],
                        &rec,
                    );
                    0
                }
                Err(e) => {
                    rec.mark("wgpu_device", format!("BLOCKED: {e}"));
                    write_out(
                        &o,
                        vec![("status", Json::str(format!("BLOCKED: {e}")))],
                        &rec,
                    );
                    3
                }
            }
        }
        "empty" => run_window(&o, rec, gpu),
        other => {
            eprintln!("render-probe: unknown mode '{other}' (none|wgpu|empty)");
            2
        }
    }
}

#[derive(Debug, Default)]
struct WindowFacts {
    adapter_name: String,
    adapter_backend: String,
    driver: String,
    driver_info: String,
    surface_format: String,
    frames_idle: u64,
    intervals_ms: Vec<f64>,
    screenshot_hash: u64,
    screenshot_size: (usize, usize),
    first_frame_ms: f64,
    finished: bool,
}

struct ProbeApp {
    o: Opts,
    rec: Arc<Mutex<Recorder>>,
    facts: Arc<Mutex<WindowFacts>>,
    _gpu: GpuThread,
    started: Instant,
    phase: u8,
    phase_start: Instant,
    last_frame: Option<Instant>,
    shot_hash: Arc<AtomicU64>,
    shot_requested: bool,
}

impl eframe::App for ProbeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        let t = now.duration_since(self.phase_start).as_secs_f64();
        // deterministic content so that the pixels of different backends can be compared
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("MomentForge renderer probe");
            ui.label("static content: label, rectangles, no thumbnails, no video");
            let r = ui.available_rect_before_wrap();
            for k in 0..6u8 {
                let x = r.min.x + 20.0 + f32::from(k) * 90.0;
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        egui::pos2(x, r.min.y + 60.0),
                        egui::vec2(80.0, 80.0),
                    ),
                    4.0,
                    egui::Color32::from_rgb(40 * k, 255 - 40 * k, 128),
                );
            }
            if self.phase == 2 {
                // moving bar, only in the animation phase
                let x = r.min.x + 20.0 + ((t * 300.0) % 500.0) as f32;
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        egui::pos2(x, r.min.y + 160.0),
                        egui::vec2(40.0, 40.0),
                    ),
                    0.0,
                    egui::Color32::WHITE,
                );
            }
        });
        if self.phase == 0 {
            // first frame: window, surface and renderer exist now
            if let Ok(mut f) = self.facts.lock() {
                f.first_frame_ms = now.duration_since(self.started).as_secs_f64() * 1e3;
            }
            if let Ok(mut r) = self.rec.lock() {
                r.mark("window_first_frame", "window + surface + egui renderer");
            }
            self.phase = 1;
            self.phase_start = now;
        }
        match self.phase {
            1 => {
                if let Ok(mut f) = self.facts.lock() {
                    f.frames_idle += 1;
                }
                ctx.request_repaint_after(Duration::from_millis(500)); // sampling tick only: idle means 2 frames per second
                if !self.shot_requested && t > 1.0 {
                    self.shot_requested = true;
                    let h = Arc::clone(&self.shot_hash);
                    let facts = Arc::clone(&self.facts);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                        egui::ScreenshotCallback::new(move |img| {
                            h.store(fnv(img.as_raw()), Ordering::Release);
                            if let Ok(mut f) = facts.lock() {
                                f.screenshot_size = (img.size[0], img.size[1]);
                            }
                        }),
                    ));
                }
                if t >= self.o.idle_secs {
                    if let Ok(mut r) = self.rec.lock() {
                        r.mark(
                            "window_idle_end",
                            format!("{} s idle (2 Hz tick)", self.o.idle_secs),
                        );
                    }
                    self.phase = 2;
                    self.phase_start = now;
                    self.last_frame = None;
                }
            }
            2 => {
                if let Some(l) = self.last_frame
                    && let Ok(mut f) = self.facts.lock()
                {
                    f.intervals_ms
                        .push(now.duration_since(l).as_secs_f64() * 1e3);
                }
                self.last_frame = Some(now);
                ctx.request_repaint();
                if t >= self.o.anim_secs {
                    if let Ok(mut r) = self.rec.lock() {
                        r.mark(
                            "window_animation_end",
                            format!("{} s continuous repaint", self.o.anim_secs),
                        );
                    }
                    if let Ok(mut f) = self.facts.lock() {
                        f.screenshot_hash = self.shot_hash.load(Ordering::Acquire);
                        f.finished = true;
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    self.phase = 3; // closing: no further stages
                }
            }
            _ => {}
        }
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let k = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[k.min(sorted.len() - 1)]
}

fn run_window(o: &Opts, rec: Recorder, gpu: GpuThread) -> i32 {
    let rec = Arc::new(Mutex::new(rec));
    let facts = Arc::new(Mutex::new(WindowFacts::default()));
    let wgpu_options = eframe::egui_wgpu::WgpuConfiguration {
        wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(setup_for(o)),
        ..Default::default()
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MomentForge renderer probe")
            .with_inner_size([o.window.0, o.window.1]),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        ..Default::default()
    };
    let started = Instant::now();
    let (rec2, facts2, o2) = (Arc::clone(&rec), Arc::clone(&facts), o.clone());
    let result = eframe::run_native(
        "MomentForge renderer probe",
        options,
        Box::new(move |cc| {
            if let Some(rs) = &cc.wgpu_render_state {
                let info = rs.adapter.get_info();
                if let Ok(mut f) = facts2.lock() {
                    f.adapter_name = info.name.clone();
                    f.adapter_backend = format!("{:?}", info.backend);
                    f.driver = info.driver.clone();
                    f.driver_info = info.driver_info.clone();
                    f.surface_format = format!("{:?}", rs.target_format);
                }
                if let Ok(mut r) = rec2.lock() {
                    r.mark(
                        "renderer_created",
                        format!("{:?} / {}", info.backend, info.name),
                    );
                }
            }
            Ok(Box::new(ProbeApp {
                o: o2,
                rec: rec2,
                facts: facts2,
                _gpu: gpu,
                started,
                phase: 0,
                phase_start: Instant::now(),
                last_frame: None,
                shot_hash: Arc::new(AtomicU64::new(0)),
                shot_requested: false,
            }))
        }),
    );
    if let Err(e) = &result {
        eprintln!("render-probe: window failed: {e}");
    }
    let (Ok(mut rec), Ok(f)) = (rec.lock(), facts.lock()) else {
        return 3;
    };
    rec.mark("window_closed", "");
    let mut iv = f.intervals_ms.clone();
    iv.sort_by(f64::total_cmp);
    let n = iv.len();
    let mean = if n == 0 {
        f64::NAN
    } else {
        iv.iter().sum::<f64>() / n as f64
    };
    let st = |name: &str| rec.stages.iter().find(|s| s.name == name).cloned();
    let cpu_between = |a: &str, b: &str| match (st(a), st(b)) {
        (Some(x), Some(y)) => x
            .cpu_ms
            .zip(y.cpu_ms)
            .map(|(c0, c1)| (c1 - c0, y.t_s - x.t_s)),
        _ => None,
    };
    let idle_cpu = cpu_between("window_first_frame", "window_idle_end");
    let anim_cpu = cpu_between("window_idle_end", "window_animation_end");
    let pct = |v: Option<(f64, f64)>| Json::opt(v.map(|(c, t)| 100.0 * c / 1000.0 / t));
    write_out(
        o,
        vec![
            ("adapter_name", Json::str(&f.adapter_name)),
            ("adapter_backend", Json::str(&f.adapter_backend)),
            ("driver", Json::str(&f.driver)),
            ("driver_info", Json::str(&f.driver_info)),
            ("surface_format", Json::str(&f.surface_format)),
            (
                "run_finished_normally",
                Json::Bool(f.finished && result.is_ok()),
            ),
            ("first_frame_ms", Json::Num(f.first_frame_ms)),
            ("frames_idle_phase", Json::UInt(f.frames_idle)),
            ("idle_cpu_percent_of_one_core", pct(idle_cpu)),
            ("animation_cpu_percent_of_one_core", pct(anim_cpu)),
            ("animation_frames", Json::UInt(n as u64)),
            ("frame_interval_mean_ms", Json::Num(mean)),
            ("frame_interval_p50_ms", Json::Num(percentile(&iv, 0.5))),
            ("frame_interval_p95_ms", Json::Num(percentile(&iv, 0.95))),
            ("frame_interval_p99_ms", Json::Num(percentile(&iv, 0.99))),
            (
                "frame_interval_max_ms",
                Json::Num(iv.last().copied().unwrap_or(f64::NAN)),
            ),
            (
                "screenshot_pixels_fnv64",
                Json::str(format!("{:016x}", f.screenshot_hash)),
            ),
            (
                "screenshot_size",
                Json::str(format!("{}x{}", f.screenshot_size.0, f.screenshot_size.1)),
            ),
            (
                "gpu_utilisation",
                Json::str("NOT MEASURED: no GPU engine counter is read by the harness"),
            ),
        ],
        &rec,
    );
    i32::from(!(f.finished && result.is_ok())) * 3
}
