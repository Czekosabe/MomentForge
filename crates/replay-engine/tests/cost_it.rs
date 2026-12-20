//! Task 051: the cost of the pipeline on synthetic material, by phase: (1) the own source drained without any recording, (2) buffering, (3) buffering
//! with exact saves. The phases are written with wall-clock milliseconds to `phases.csv`; `perf-results/task051/sample-cost.ps1` samples the process tree
//! (CPU, GPU engines, memory, I/O) once a second from outside. Frame loss is read from the engine statistics. Nothing is captured.
mod common;

use replay_engine::synth::SynthProvider;
use replay_engine::{Engine, ExportStrategy, MediaProvider, SlotResult};
use std::io::Write;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_millis() as u64
}

#[test]
#[ignore = "real FFmpeg/NVENC for ~5 minutes; scripts/test-replay-engine.ps1 -Target cost, with the sampler"]
fn the_cost_of_the_source_alone_of_buffering_and_of_buffering_with_saves() {
    let work = common::work_dir("cost");
    let library = work.join("Library");
    let clips = library.join("Clips");
    std::fs::create_dir_all(&clips).expect("clips");
    let call_log = work.join("calls.log");
    let mut cfg = common::config(&work.join("buffer"), &library, &call_log);
    cfg.history = Duration::from_secs(60);
    cfg.strategy = ExportStrategy::Exact;
    cfg.max_bytes = 600 * 1024 * 1024;
    let mut phases = std::fs::File::create(work.join("phases.csv")).expect("phases");
    writeln!(phases, "phase,start_ms,end_ms,detail").expect("write");
    println!("COSTDIR {}", work.display());

    // 0. quiet baseline of the test process
    let (s0, e0) = (now_ms(), {
        std::thread::sleep(Duration::from_secs(10));
        now_ms()
    });
    writeln!(phases, "idle,{s0},{e0},").expect("write");

    // 1. the own source drained: the generator only (no encoder, no buffer, no files)
    let (mut prov, _c) = SynthProvider::new(
        1920,
        1080,
        60,
        3,
        Some(60 * 61),
        Duration::from_millis(200),
        3,
    );
    let s1 = now_ms();
    let t = Instant::now();
    let mut slots = 0u64;
    while t.elapsed() < Duration::from_secs(60) {
        match prov.next_slot() {
            SlotResult::Slot(_) => slots += 1,
            _ => break,
        }
    }
    let e1 = now_ms();
    writeln!(phases, "source-only,{s1},{e1},slots={slots}").expect("write");
    println!("COST source-only: {slots} slots in {:?}", t.elapsed());
    drop(prov);

    // 2. buffering: the engine with its encoder, 60 s
    let (prov, _c) = SynthProvider::new(
        1920,
        1080,
        60,
        3,
        Some(60 * 200),
        Duration::from_millis(1500),
        5,
    );
    let engine = Engine::start(cfg.clone(), Box::new(prov.with_noise_rows(270))).expect("start");
    while engine.stats().fragments_accepted < 5 {
        std::thread::sleep(Duration::from_millis(100));
    }
    let st0 = engine.stats();
    let (s2, t2) = (now_ms(), Instant::now());
    std::thread::sleep(Duration::from_secs(60));
    let st1 = engine.stats();
    let e2 = now_ms();
    writeln!(
        phases,
        "buffering,{s2},{e2},frames={} fragments={} bytes_in_buffer={} elapsed_ms={}",
        st1.frames_written - st0.frames_written,
        st1.fragments_accepted - st0.fragments_accepted,
        st1.bytes,
        t2.elapsed().as_millis()
    )
    .expect("write");
    println!("COST buffering: {st0:?} -> {st1:?}");

    // 3. buffering with exact saves: 30 s clips every 25 s for 100 s
    let (s3, t3) = (now_ms(), Instant::now());
    let f0 = engine.stats();
    let mut handles = Vec::new();
    for k in 0..4u64 {
        let due = t3 + Duration::from_secs(25 * k);
        while Instant::now() < due {
            std::thread::sleep(Duration::from_millis(50));
        }
        handles.push(
            engine
                .request_save(Instant::now(), Duration::from_secs(30), &clips)
                .expect("save"),
        );
    }
    while t3.elapsed() < Duration::from_secs(100) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let f1 = engine.stats();
    let e3 = now_ms();
    let mut details = String::new();
    for h in &handles {
        let rep = h.wait(Duration::from_secs(120)).expect("report");
        println!("COST save: {rep:?}");
        assert!(rep.failure.is_none(), "{rep:?}");
        details.push_str(&format!(
            "[ready_ms={} export_ms={} bytes={}]",
            rep.ready_ms, rep.export_ms, rep.bytes
        ));
    }
    writeln!(
        phases,
        "buffering+saves,{s3},{e3},frames={} fragments={} saves=4 {details}",
        f1.frames_written - f0.frames_written,
        f1.fragments_accepted - f0.fragments_accepted
    )
    .expect("write");
    println!("COST buffering+saves: {f0:?} -> {f1:?}");
    let fin = engine.stats();
    assert_eq!(fin.encoder_starts, 1);
    let stop = engine.stop(Duration::from_secs(20));
    println!("COST stop {stop:?}");
}
