//! EXPERIMENT (Task 004, L-13): does `GetProcessMemoryInfo` ever return `PeakWorkingSetSize < WorkingSetSize`
//! within ONE call? Samples the own process in a tight loop while other threads allocate, touch and free memory.
//! Every anomaly is kept with its raw values (never clamped). Prints a JSON summary to stdout.
//!
//! Usage: `ws_anomaly [samples] [alloc_threads]` (defaults: 3_000_000 samples, 3 allocator threads).

use mf_harness::win::ProcessProbe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let samples: u64 = args
        .get(1)
        .and_then(|v| v.parse().ok())
        .unwrap_or(3_000_000);
    let threads: usize = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(3);

    let stop = Arc::new(AtomicBool::new(false));
    let mut workers = Vec::new();
    for t in 0..threads {
        let stop = Arc::clone(&stop);
        workers.push(std::thread::spawn(move || {
            let mut round = 0u64;
            while !stop.load(Ordering::Relaxed) {
                // 1..64 MiB blocks, touched page by page, then freed (the OS may trim the working set at any time).
                let mib = 1 + ((round + t as u64 * 7) % 64) as usize;
                let mut v = vec![0u8; mib * 1024 * 1024];
                for i in (0..v.len()).step_by(4096) {
                    v[i] = 1;
                }
                std::hint::black_box(&v);
                drop(v);
                round += 1;
            }
            round
        }));
    }

    let probe = ProcessProbe::open(std::process::id()).expect("open self");
    let mut anomalies: Vec<(u64, u64, u64, u64)> = Vec::new(); // (index, peak, ws, ws-peak)
    let mut peak_decreased = 0u64;
    let mut last_peak = 0u64;
    let mut max_gap = 0u64;
    for i in 0..samples {
        let m = probe.sample().expect("sample");
        let (peak, ws) = (
            m.peak_working_set.expect("peak"),
            m.working_set.expect("ws"),
        );
        if peak < ws {
            let gap = ws - peak;
            max_gap = max_gap.max(gap);
            if anomalies.len() < 50 {
                anomalies.push((i, peak, ws, gap));
            }
            // counted separately beyond the first 50 stored
            ANOM.fetch_add(1, Ordering::Relaxed);
        }
        if peak < last_peak {
            peak_decreased += 1;
        }
        last_peak = peak;
    }
    stop.store(true, Ordering::Relaxed);
    let rounds: u64 = workers.into_iter().map(|w| w.join().unwrap_or(0)).sum();

    println!("{{");
    println!("  \"samples\": {samples},");
    println!("  \"alloc_threads\": {threads},");
    println!("  \"alloc_rounds\": {rounds},");
    println!(
        "  \"anomalies_peak_lt_ws\": {},",
        ANOM.load(Ordering::Relaxed)
    );
    println!("  \"peak_decreased_between_samples\": {peak_decreased},");
    println!("  \"max_gap_bytes\": {max_gap},");
    println!("  \"first_anomalies_index_peak_ws_gap\": {anomalies:?}");
    println!("}}");
}

static ANOM: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
