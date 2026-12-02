//! `mf-life` — resource lifecycle experiments of the playback PoC (Task 008, L-38). EXPERIMENTAL.
//!
//! Usage: `mf-life --scenario NAME --n N [--warmup W] [--file F] [--files A,B,C] [--luid L] [--flush 0|1] [--hold-ms M]`
//!
//! Scenarios (one JSON object on stdout; verdicts are judged by scripts/run-p01g-r.ps1, not here):
//!   adapter         DXGI factory + adapter enumeration only
//!   device          `Gpu::new` (D3D11 device + DXGI device manager), dropped every cycle
//!   decoder-new     new `Gpu` + `VideoSource` (decoder) + 3 frames, everything dropped every cycle
//!   decoder-shared  one `Gpu`, a `VideoSource` + 3 frames per cycle
//!   player-new      new `Gpu` + full `VideoPlayer` (presenter, threads) + 10 frames + close, every cycle
//!   player-shared   one `Gpu`, full `VideoPlayer` + 10 frames + close, every cycle
//!   cancel          one `Gpu`, `VideoPlayer::open` and drop after `--hold-ms` (0 = immediately), no frame read
//!   switch          one `Gpu`, cycles through `--files`, each opened, 5 frames, closed
//!   error           one `Gpu`, opens every file of `--files` (missing/empty/garbage/truncated), nothing may be left behind
//! After `--warmup` cycles the baseline is taken; per cycle it records private bytes, working set, handles, GPU memory of this process
//! (dedicated / shared, DXGI `QueryVideoMemoryInfo`), live application objects and the COM reference count of the shared device.

#![deny(unsafe_code)]

use std::time::{Duration, Instant};

use mf_harness::json::Json;
use playback_poc::live;
use playback_poc::media::{Gpu, VideoSource};
use playback_poc::player::{Event, VideoPlayer, new_clock};
use playback_poc::sysinfo;
use windows::Win32::Graphics::Dxgi::IDXGIAdapter1;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn num(args: &[String], name: &str, d: f64) -> f64 {
    arg(args, name).and_then(|v| v.parse().ok()).unwrap_or(d)
}

fn fail(msg: &str) -> ! {
    eprintln!("mf-life: {msg}");
    std::process::exit(2);
}

const MIB: f64 = 1_048_576.0;

#[derive(Clone, Copy, Default)]
struct Sample {
    private: u64,
    working_set: u64,
    handles: u32,
    gpu_dedicated: u64,
    gpu_shared: u64,
}

fn sample(adapter: &IDXGIAdapter1) -> Sample {
    let (d, s) = sysinfo::gpu_memory(adapter).unwrap_or((0, 0));
    Sample {
        private: sysinfo::private_bytes(),
        working_set: sysinfo::working_set(),
        handles: sysinfo::handles(),
        gpu_dedicated: d,
        gpu_shared: s,
    }
}

/// Least-squares slope of `y` against the index, in the unit of `y` per cycle.
fn slope(y: &[f64]) -> f64 {
    let n = y.len() as f64;
    if y.len() < 2 {
        return 0.0;
    }
    let mx = (n - 1.0) / 2.0;
    let my = y.iter().sum::<f64>() / n;
    let (mut num, mut den) = (0.0, 0.0);
    for (i, v) in y.iter().enumerate() {
        num += (i as f64 - mx) * (v - my);
        den += (i as f64 - mx).powi(2);
    }
    num / den
}

fn mean(y: &[f64]) -> f64 {
    if y.is_empty() {
        0.0
    } else {
        y.iter().sum::<f64>() / y.len() as f64
    }
}

fn pull_frames(p: &mut VideoPlayer, want: usize) {
    let mut got = 0;
    let mut guard = 0;
    while got < want && guard < 400 {
        guard += 1;
        if let Ok(Event::Presented { .. }) = p.step(Duration::from_secs(5), false) {
            got += 1;
        }
    }
}

fn new_gpu(luid: Option<&str>) -> Gpu {
    Gpu::new(luid).unwrap_or_else(|e| fail(&format!("GPU: {e}")))
}

fn series_json(name: &str, v: &[f64]) -> (String, Json) {
    (
        name.to_string(),
        Json::Arr(v.iter().map(|x| Json::Num(*x)).collect()),
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scenario = arg(&args, "--scenario").unwrap_or_else(|| fail("--scenario required"));
    let n = num(&args, "--n", 30.0) as usize;
    let warm = num(&args, "--warmup", 3.0) as usize;
    let hold = Duration::from_millis(num(&args, "--hold-ms", 0.0) as u64);
    let flush = arg(&args, "--flush").is_none_or(|v| v != "0");
    let luid = arg(&args, "--luid");
    let file = arg(&args, "--file");
    let files: Vec<String> = arg(&args, "--files")
        .map(|s| s.split(',').map(str::to_string).collect())
        .unwrap_or_default();
    let adapter = capture_poc::gpuinfo::find_adapter(luid.as_deref())
        .unwrap_or_else(|e| fail(&format!("adapter: {e}")));
    let need_file = || file.clone().unwrap_or_else(|| fail("--file required"));

    // one device for the "shared" scenarios (the product design: a long-lived device per adapter)
    let shared = matches!(
        scenario.as_str(),
        "decoder-shared" | "player-shared" | "cancel" | "switch" | "error"
    )
    .then(|| new_gpu(luid.as_deref()));
    let shared_refs_baseline = shared.as_ref().map(|g| sysinfo::com_refcount(&g.device));

    let (mut priv_mib, mut ws_mib, mut handles, mut gpu_d, mut gpu_s) =
        (vec![], vec![], vec![], vec![], vec![]);
    let mut dev_refs_after: Vec<f64> = Vec::new();
    let mut live_max = [0i64; 6];
    let mut cycle_ms = Vec::new();
    let mut base = Sample::default();
    let mut last_device_check = Json::Null;
    let (mut mid_gpu_d, mut mid_gpu_s) = (Vec::<f64>::new(), Vec::<f64>::new());

    for i in 0..(warm + n) {
        let t0 = Instant::now();
        match scenario.as_str() {
            "adapter" => {
                let a = capture_poc::gpuinfo::find_adapter(luid.as_deref())
                    .unwrap_or_else(|e| fail(&format!("adapter: {e}")));
                drop(a);
            }
            "device" => {
                let g = new_gpu(luid.as_deref());
                if flush {
                    g.flush_and_clear();
                }
                let refs = sysinfo::com_refcount(&g.device);
                dev_refs_after.push(f64::from(refs));
                drop(g);
            }
            "decoder-new" | "decoder-shared" => {
                let own;
                let g = if let Some(s) = shared.as_ref() {
                    s
                } else {
                    own = new_gpu(luid.as_deref());
                    &own
                };
                {
                    let mut v = VideoSource::open(&need_file(), Some(g))
                        .unwrap_or_else(|e| fail(&format!("open: {e}")));
                    for _ in 0..3 {
                        let f = v.read_next().unwrap_or_else(|e| fail(&e));
                        drop(f);
                    }
                    let m = sample(&adapter);
                    mid_gpu_d.push(m.gpu_dedicated as f64 / MIB);
                    mid_gpu_s.push(m.gpu_shared as f64 / MIB);
                }
                if flush {
                    g.flush_and_clear();
                }
                dev_refs_after.push(f64::from(sysinfo::com_refcount(&g.device)));
            }
            "player-new" | "player-shared" => {
                let own;
                let g = if let Some(s) = shared.as_ref() {
                    s
                } else {
                    own = new_gpu(luid.as_deref());
                    &own
                };
                {
                    let clock = new_clock(0);
                    let mut p = VideoPlayer::open(&need_file(), g, true, false, clock)
                        .unwrap_or_else(|e| fail(&format!("player: {e}")));
                    p.seek(0, true);
                    pull_frames(&mut p, 10);
                    let m = sample(&adapter);
                    mid_gpu_d.push(m.gpu_dedicated as f64 / MIB);
                    mid_gpu_s.push(m.gpu_shared as f64 / MIB);
                    p.close();
                }
                if flush {
                    g.flush_and_clear();
                }
                dev_refs_after.push(f64::from(sysinfo::com_refcount(&g.device)));
            }
            "cancel" => {
                let g = shared.as_ref().unwrap_or_else(|| fail("internal"));
                {
                    let clock = new_clock(0);
                    let mut p = VideoPlayer::open(&need_file(), g, true, false, clock)
                        .unwrap_or_else(|e| fail(&format!("player: {e}")));
                    p.seek(0, true);
                    if !hold.is_zero() {
                        std::thread::sleep(hold);
                    }
                    p.close();
                }
                if flush {
                    g.flush_and_clear();
                }
                dev_refs_after.push(f64::from(sysinfo::com_refcount(&g.device)));
            }
            "error" => {
                let g = shared.as_ref().unwrap_or_else(|| fail("internal"));
                if files.is_empty() {
                    fail("--files needs the damaged/missing files");
                }
                for path in &files {
                    let clock = new_clock(0);
                    // the open is expected to fail or to succeed on a damaged file; either way nothing may be left behind
                    if let Ok(mut p) = VideoPlayer::open(path, g, true, false, clock) {
                        p.seek(0, true);
                        pull_frames(&mut p, 2);
                        p.close();
                    }
                    let _ = VideoSource::open(path, Some(g));
                }
                if flush {
                    g.flush_and_clear();
                }
                dev_refs_after.push(f64::from(sysinfo::com_refcount(&g.device)));
            }
            "switch" => {
                let g = shared.as_ref().unwrap_or_else(|| fail("internal"));
                if files.len() < 2 {
                    fail("--files needs at least two files");
                }
                let path = &files[i % files.len()];
                {
                    let clock = new_clock(0);
                    let mut p = VideoPlayer::open(path, g, true, false, clock)
                        .unwrap_or_else(|e| fail(&format!("player: {e}")));
                    p.seek(0, true);
                    pull_frames(&mut p, 5);
                    p.close();
                }
                if flush {
                    g.flush_and_clear();
                }
                dev_refs_after.push(f64::from(sysinfo::com_refcount(&g.device)));
            }
            other => fail(&format!("unknown scenario {other}")),
        }
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        let s = sample(&adapter);
        if i + 1 == warm {
            base = s;
        }
        if i >= warm {
            priv_mib.push(s.private as f64 / MIB);
            ws_mib.push(s.working_set as f64 / MIB);
            handles.push(f64::from(s.handles));
            gpu_d.push(s.gpu_dedicated as f64 / MIB);
            gpu_s.push(s.gpu_shared as f64 / MIB);
            cycle_ms.push(ms);
            for (k, (_, v)) in live::snapshot().iter().enumerate() {
                live_max[k] = live_max[k].max(*v);
            }
        }
    }

    // reference count of the shared device once everything has quiesced (the Source Reader releases some references asynchronously)
    std::thread::sleep(Duration::from_millis(500));
    let refs_quiesced = shared.as_ref().map(|g| sysinfo::com_refcount(&g.device));

    // proof of device destruction for the "new device" scenarios: all other holders gone -> one reference left (ours) -> Release returns 0
    if matches!(scenario.as_str(), "device" | "decoder-new" | "player-new") {
        let g = new_gpu(luid.as_deref());
        let dev = g.device.clone();
        let refs_with_holders = sysinfo::com_refcount(&dev);
        drop(g);
        let refs_alone = sysinfo::com_refcount(&dev);
        let remaining = sysinfo::release_and_count(dev);
        last_device_check = Json::obj([
            (
                "refs_with_gpu_wrapper_alive",
                Json::UInt(u64::from(refs_with_holders)),
            ),
            (
                "refs_after_wrapper_dropped",
                Json::UInt(u64::from(refs_alone)),
            ),
            ("refs_after_final_release", Json::UInt(u64::from(remaining))),
        ]);
    }

    let third = (priv_mib.len() / 3).max(1);
    let thirds_mean = |v: &[f64]| -> (f64, f64, f64) {
        let t = (v.len() / 3).max(1);
        (
            mean(&v[..t.min(v.len())]),
            mean(&v[t.min(v.len())..(2 * t).min(v.len())]),
            mean(&v[(v.len().saturating_sub(t))..]),
        )
    };
    let (m1, m2, m3) = thirds_mean(&priv_mib);
    let (w1, w2, w3) = thirds_mean(&ws_mib);
    let plateau_slope_last_third = slope(&priv_mib[priv_mib.len().saturating_sub(third)..]);
    let summary = Json::obj([
        ("scenario", Json::str(scenario.clone())),
        ("cycles_measured", Json::UInt(priv_mib.len() as u64)),
        ("warmup_cycles", Json::UInt(warm as u64)),
        ("flush_and_clear_each_cycle", Json::Bool(flush)),
        ("hold_ms_before_cancel", Json::Num(hold.as_secs_f64() * 1e3)),
        (
            "adapter",
            Json::str(
                shared
                    .as_ref()
                    .map_or_else(String::new, |g| g.adapter.clone()),
            ),
        ),
        ("private_mib_slope_per_cycle", Json::Num(slope(&priv_mib))),
        (
            "private_mib_slope_last_third",
            Json::Num(plateau_slope_last_third),
        ),
        (
            "private_mib_first_to_last",
            Json::Num(
                priv_mib.last().copied().unwrap_or(0.0) - priv_mib.first().copied().unwrap_or(0.0),
            ),
        ),
        (
            "private_mib_from_baseline_to_last",
            Json::Num(priv_mib.last().copied().unwrap_or(0.0) - base.private as f64 / MIB),
        ),
        ("working_set_mib_slope_per_cycle", Json::Num(slope(&ws_mib))),
        (
            "private_mib_mean_of_thirds",
            Json::Arr(vec![Json::Num(m1), Json::Num(m2), Json::Num(m3)]),
        ),
        (
            "working_set_mib_mean_of_thirds",
            Json::Arr(vec![Json::Num(w1), Json::Num(w2), Json::Num(w3)]),
        ),
        (
            "private_mib_min",
            Json::Num(priv_mib.iter().copied().fold(f64::MAX, f64::min)),
        ),
        (
            "private_mib_max",
            Json::Num(priv_mib.iter().copied().fold(f64::MIN, f64::max)),
        ),
        (
            "handles_first_to_last",
            Json::Num(
                handles.last().copied().unwrap_or(0.0) - handles.first().copied().unwrap_or(0.0),
            ),
        ),
        (
            "handles_max_minus_first",
            Json::Num(
                handles.iter().copied().fold(f64::MIN, f64::max)
                    - handles.first().copied().unwrap_or(0.0),
            ),
        ),
        (
            "gpu_dedicated_mib_slope_per_cycle",
            Json::Num(slope(&gpu_d)),
        ),
        (
            "gpu_dedicated_mib_first_to_last",
            Json::Num(gpu_d.last().copied().unwrap_or(0.0) - gpu_d.first().copied().unwrap_or(0.0)),
        ),
        ("gpu_shared_mib_slope_per_cycle", Json::Num(slope(&gpu_s))),
        (
            "gpu_shared_mib_first_to_last",
            Json::Num(gpu_s.last().copied().unwrap_or(0.0) - gpu_s.first().copied().unwrap_or(0.0)),
        ),
        ("cycle_ms_mean", Json::Num(mean(&cycle_ms))),
        (
            "gpu_dedicated_mib_while_decoder_alive_max",
            Json::Num(mid_gpu_d.iter().copied().fold(0.0, f64::max)),
        ),
        (
            "gpu_shared_mib_while_decoder_alive_max",
            Json::Num(mid_gpu_s.iter().copied().fold(0.0, f64::max)),
        ),
        (
            "device_refs_after_quiesce_shared",
            refs_quiesced.map_or(Json::Null, |v| Json::UInt(u64::from(v))),
        ),
        (
            "device_refs_baseline_shared",
            shared_refs_baseline.map_or(Json::Null, |v| Json::UInt(u64::from(v))),
        ),
        (
            "device_refs_after_cycle_min",
            Json::Num(dev_refs_after.iter().copied().fold(f64::MAX, f64::min)),
        ),
        (
            "device_refs_after_cycle_max",
            Json::Num(dev_refs_after.iter().copied().fold(f64::MIN, f64::max)),
        ),
        ("device_destruction_check", last_device_check),
        (
            "live_objects_max_during_run",
            Json::Obj(
                live::snapshot()
                    .iter()
                    .enumerate()
                    .map(|(k, (name, _))| ((*name).to_string(), Json::Num(live_max[k] as f64)))
                    .collect(),
            ),
        ),
        (
            "live_objects_at_end",
            Json::Obj(
                live::snapshot()
                    .iter()
                    .map(|(name, v)| ((*name).to_string(), Json::Num(*v as f64)))
                    .collect(),
            ),
        ),
    ]);
    let mut series = vec![];
    for (name, v) in [
        ("private_mib", &priv_mib),
        ("working_set_mib", &ws_mib),
        ("handles", &handles),
        ("gpu_dedicated_mib", &gpu_d),
        ("gpu_shared_mib", &gpu_s),
        ("device_refs_after_cycle", &dev_refs_after),
    ] {
        series.push(series_json(name, v));
    }
    let out = Json::obj([("summary", summary), ("series", Json::Obj(series))]);
    println!("{}", out.pretty());
}
