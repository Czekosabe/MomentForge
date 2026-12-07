//! `mf-seekprobe` — phase breakdown of ONE exact seek on the Media Foundation Source Reader (Task 020, SEEK-R01, diagnosis of L-142). EXPERIMENTAL.
//!
//! Usage: `mf-seekprobe --file F --targets 4.5,9,13.5 [--preroll-ms 2500] [--mode exact|fast] [--reps 3] [--cpu] [--warm 1] [--luid L]`
//!
//! For every target (seconds) it repeats the work of the player's decode thread for an exact seek WITHOUT the presenter, the audio engine and the UI:
//!   1. `SetCurrentPosition(target - preroll)`           -> `seek_ms`
//!   2. the first `ReadSample` (the decoder starts from the random-access point it chose) -> `first_ms`
//!   3. frames are read and dropped until PTS >= target       -> `frames`, `rest_ms`, `ms_per_frame`
//!
//! It also reports where the Source Reader landed (`landing_s`, the PTS of the first frame it returned) so that the distance decoded from the access
//! point is a measured number, not an assumption. `--cpu` omits the Direct3D manager (software decode) for comparison. Prints one JSON object per
//! measurement on stdout; nothing is written to disk and no frame content is read.

#![deny(unsafe_code)]

use std::time::Instant;

use playback_poc::media::{Gpu, VideoSource};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn fail(msg: &str) -> ! {
    eprintln!("mf-seekprobe: {msg}");
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let file = arg(&args, "--file").unwrap_or_else(|| fail("--file is required"));
    let targets: Vec<f64> = arg(&args, "--targets")
        .unwrap_or_else(|| fail("--targets is required"))
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let preroll_ms: i64 = arg(&args, "--preroll-ms")
        .and_then(|v| v.parse().ok())
        .unwrap_or(2500);
    let fast = arg(&args, "--mode").as_deref() == Some("fast");
    let reps: usize = arg(&args, "--reps")
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    let cpu = args.iter().any(|a| a == "--cpu");
    let gpu = if cpu {
        None
    } else {
        Some(
            Gpu::new(arg(&args, "--luid").as_deref())
                .unwrap_or_else(|e| fail(&format!("GPU: {e}"))),
        )
    };
    let t_open = Instant::now();
    let mut src = VideoSource::open(&file, gpu.as_ref()).unwrap_or_else(|e| fail(&e));
    let open_ms = t_open.elapsed().as_secs_f64() * 1e3;
    eprintln!(
        "opened in {open_ms:.0} ms: {}x{} {} decoder='{}' d3d11_aware={} output={}",
        src.size.0,
        src.size.1,
        src.codec,
        src.evidence.decoder_name,
        src.evidence.d3d11_aware,
        src.evidence.output_subtype
    );
    const HNS: f64 = 1e7;
    for rep in 0..reps {
        for &t in &targets {
            let target = (t * HNS) as i64;
            let back = if fast { 0 } else { preroll_ms * 10_000 };
            let point = (target - back).max(0);
            let t0 = Instant::now();
            if let Err(e) = src.seek(point) {
                fail(&e);
            }
            let seek_ms = t0.elapsed().as_secs_f64() * 1e3;
            let t1 = Instant::now();
            let mut first_ms = 0.0;
            let mut landing = None;
            let mut frames = 0u64;
            let mut delivered_ts = None;
            let mut gpu_frames = 0u64;
            loop {
                match src.read_next() {
                    Ok(Some(f)) => {
                        frames += 1;
                        if f.tex.is_some() {
                            gpu_frames += 1;
                        }
                        if landing.is_none() {
                            landing = Some(f.ts);
                            first_ms = t1.elapsed().as_secs_f64() * 1e3;
                        }
                        // exact: stop at the first frame not earlier than the target (1 us tolerance as in player::seek); fast: the first frame
                        if fast || f.ts + 10 >= target {
                            delivered_ts = Some(f.ts);
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(e) => fail(&e),
                }
            }
            let total_ms = t0.elapsed().as_secs_f64() * 1e3;
            let rest_ms = total_ms - seek_ms - first_ms;
            let per = if frames > 1 {
                rest_ms / (frames - 1) as f64
            } else {
                0.0
            };
            println!(
                "{{\"rep\":{rep},\"target_s\":{t},\"point_s\":{:.3},\"mode\":\"{}\",\"cpu\":{cpu},\"seek_ms\":{seek_ms:.1},\"first_ms\":{first_ms:.1},\"rest_ms\":{rest_ms:.1},\"total_ms\":{total_ms:.1},\"frames\":{frames},\"gpu_frames\":{gpu_frames},\"ms_per_frame_after_first\":{per:.2},\"landing_s\":{},\"delivered_s\":{}}}",
                point as f64 / HNS,
                if fast { "fast" } else { "exact" },
                landing.map_or("null".into(), |v| format!("{:.3}", v as f64 / HNS)),
                delivered_ts.map_or("null".into(), |v| format!("{:.3}", v as f64 / HNS)),
            );
        }
    }
}
