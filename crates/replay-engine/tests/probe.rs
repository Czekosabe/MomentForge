//! Task 050: what the buffer fragments really contain (time scales, decode times, sample durations, composition offsets, edit lists, decoder configuration).
//! One live session, nothing captured; prints a report (`--nocapture`). `scripts/test-replay-engine.ps1 -Filter probe`.
mod common;

use replay_engine::Engine;
use replay_engine::isobmff::{avcc, edit_lists, fragment_detail, parse_init};
use replay_engine::synth::SynthProvider;
use std::time::{Duration, Instant};

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn probe_the_structure_of_the_buffer_fragments() {
    let work = common::work_dir("probe");
    let library = work.join("Library");
    std::fs::create_dir_all(library.join("Clips")).expect("clips");
    let mut cfg = common::config(&work.join("buffer"), &library, &work.join("calls.log"));
    cfg.history = Duration::from_secs(30);
    cfg.keep_buffer = true;
    let (prov, _ctl) = SynthProvider::new(
        1920,
        1080,
        60,
        3,
        Some(60 * 9),
        Duration::from_millis(1500),
        11,
    );
    let e = Engine::start(cfg, Box::new(prov.with_noise_rows(270))).expect("start");
    let dir = e.dir().to_path_buf();
    let until = e.origin() + Duration::from_secs(7);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    e.stop(Duration::from_secs(10));
    let init = std::fs::read(dir.join("init.mp4")).expect("init");
    let info = parse_init(&init).expect("init");
    println!("INIT tracks {:?}", info.tracks);
    println!("INIT elst {:?}", edit_lists(&init));
    println!(
        "INIT avcC {:02x?}",
        avcc(&init).map(|v| v.iter().take(40).copied().collect::<Vec<u8>>())
    );
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .expect("dir")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("seg_"))
        .collect();
    names.sort();
    for n in names.iter().take(4) {
        let data = std::fs::read(dir.join(n)).expect("frag");
        let d = fragment_detail(&data).expect("detail");
        for t in d {
            let durs: Vec<u32> = t.samples.iter().map(|s| s.duration).collect();
            let (mn, mx) = (
                durs.iter().min().copied().unwrap_or(0),
                durs.iter().max().copied().unwrap_or(0),
            );
            let cts: Vec<i32> = t.samples.iter().map(|s| s.cts_offset).collect();
            let sync = t
                .samples
                .iter()
                .filter(|s| s.flags & 0x0001_0000 == 0)
                .count();
            println!(
                "FRAG {n} track {} base {} samples {} dur(min,max,sum) {mn} {mx} {} cts(min,max) {:?} {:?} sync {sync} first {:?} bytes {}",
                t.track_id,
                t.base_dts,
                t.samples.len(),
                durs.iter().map(|&d| u64::from(d)).sum::<u64>(),
                cts.iter().min(),
                cts.iter().max(),
                t.samples[0],
                t.samples.iter().map(|s| u64::from(s.size)).sum::<u64>()
            );
        }
    }
    println!("PROBE-OK {}", dir.display());
}
