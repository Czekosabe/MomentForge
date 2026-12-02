//! Read-volume probe of the thumbnail path (L-57, Task 011): how many bytes does THIS process read, logically, to make one thumbnail of a file?
//!
//! `mf-library --io-probe FILE... [--out FILE]`: for every file, the logical bytes and read operations of the own process (Windows I/O counters
//! of the process: they include reads served by the system file cache) around the pure-Rust container probe and around a whole thumbnail
//! generation (probe + Media Foundation open + seek to 1 s + one decoded frame). The first file is generated once beforehand as a warm-up whose
//! volume is reported separately (device and decoder creation). Physical disk traffic is NOT measured here (it needs system-wide counters).
//! File names are printed as given by the caller; callers with private recordings pass labels through a list file and do not publish the output.

use crate::thumbgen::MfThumbGenerator;
use library::thumbs::ThumbGenerator;
use media_core::probe::{ProbeLimits, probe_file};
use mf_harness::json::Json;
use mf_harness::win::ProcessProbe;
use std::path::Path;
use std::time::Instant;

fn io(p: &ProcessProbe) -> (u64, u64) {
    p.sample().ok().map_or((0, 0), |m| {
        (m.io_read_bytes.unwrap_or(0), m.io_read_ops.unwrap_or(0))
    })
}

/// Entry point; returns the process exit code.
pub fn run(argv: &[String]) -> i32 {
    let files: Vec<String> = {
        let i = argv
            .iter()
            .position(|a| a == "--io-probe")
            .map_or(0, |i| i + 1);
        argv[i..]
            .iter()
            .take_while(|a| !a.starts_with("--"))
            .cloned()
            .collect()
    };
    let out = argv
        .iter()
        .position(|a| a == "--out")
        .and_then(|i| argv.get(i + 1))
        .cloned();
    let Ok(probe) = ProcessProbe::open(std::process::id()) else {
        eprintln!("io-probe: cannot open the own process");
        return 3;
    };
    if let Err(e) = playback_poc::media::startup() {
        eprintln!("io-probe: media startup: {e}");
        return 1;
    }
    let gen_ = MfThumbGenerator;
    let mut rows = Vec::new();
    let mut warm = None;
    for (n, f) in files.iter().enumerate() {
        let path = Path::new(f);
        let size = std::fs::metadata(path).map_or(0, |m| m.len());
        if n == 0 {
            // warm-up on the first file: devices, decoder pools, DLLs; its volume is reported on its own
            let (b0, o0) = io(&probe);
            let r = gen_.generate(path, (200, 112));
            let (b1, o1) = io(&probe);
            warm = Some((b1 - b0, o1 - o0, r.is_ok()));
        }
        let (b0, o0) = io(&probe);
        let t0 = Instant::now();
        let meta = probe_file(path, &ProbeLimits::default(), None);
        let (b1, o1) = io(&probe);
        let probe_ms = t0.elapsed().as_secs_f64() * 1e3;
        let t1 = Instant::now();
        let r = gen_.generate(path, (200, 112));
        let (b2, o2) = io(&probe);
        let gen_ms = t1.elapsed().as_secs_f64() * 1e3;
        let gen_bytes = b2 - b1;
        println!(
            "FILE #{n}: size {:.1} MiB, probe read {:.2} MiB / {} ops, thumbnail read {:.2} MiB / {} ops ({:.1}% of the file), {:.0} ms, ok={}",
            size as f64 / 1_048_576.0,
            (b1 - b0) as f64 / 1_048_576.0,
            o1 - o0,
            gen_bytes as f64 / 1_048_576.0,
            o2 - o1,
            if size > 0 {
                100.0 * gen_bytes as f64 / size as f64
            } else {
                f64::NAN
            },
            gen_ms,
            r.is_ok()
        );
        rows.push(Json::obj([
            ("index", Json::UInt(n as u64)),
            ("size_bytes", Json::UInt(size)),
            ("probe_ok", Json::Bool(meta.is_ok())),
            ("probe_read_bytes", Json::UInt(b1 - b0)),
            ("probe_read_ops", Json::UInt(o1 - o0)),
            ("probe_ms", Json::Num(probe_ms)),
            ("thumbnail_ok", Json::Bool(r.is_ok())),
            (
                "thumbnail_read_bytes_including_probe",
                Json::UInt(gen_bytes),
            ),
            ("thumbnail_read_ops", Json::UInt(o2 - o1)),
            ("thumbnail_ms", Json::Num(gen_ms)),
            (
                "thumbnail_read_percent_of_file",
                Json::opt((size > 0).then(|| 100.0 * gen_bytes as f64 / size as f64)),
            ),
        ]));
    }
    let doc = Json::obj([
        ("mode", Json::str("io-probe")),
        (
            "counter",
            Json::str(
                "own-process logical I/O (GetProcessIoCounters), includes file-cache hits; no physical disk counters",
            ),
        ),
        (
            "warm_up_first_file",
            warm.map_or(Json::Null, |(b, o, ok)| {
                Json::obj([
                    ("read_bytes", Json::UInt(b)),
                    ("read_ops", Json::UInt(o)),
                    ("ok", Json::Bool(ok)),
                ])
            }),
        ),
        ("files", Json::Arr(rows)),
    ]);
    match out {
        Some(p) => {
            if let Err(e) = std::fs::write(&p, doc.pretty()) {
                eprintln!("io-probe: cannot write {p}: {e}");
                return 3;
            }
        }
        None => println!("{}", doc.pretty()),
    }
    0
}
