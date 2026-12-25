//! Task 052: the time of a Save Clip, measured stage by stage on the real engine (real FFmpeg/NVENC, the built-in generator, nothing captured).
//!
//! One session of 300 s of history serves several observations, so every variant sees the same kind of load (a live 1080p60 encode, the generator at 270 noise
//! rows, the other save in flight). The variants (audio modes) are interleaved round by round, in rotated order, so a drift of the machine does not favour one.
//! Output (all in the work folder of the run): `saves.csv` (one row per save: marks), `stages.csv` (one row per supervised process: wall, CPU, I/O, feed),
//! `run.txt` (the plan and its hash, the conditions). A run is only valid when every save succeeded; a failed save is written down and fails the test.
//!
//! Plan (environment, written into `run.txt` before the first save): `MF_ST_MODES` (comma list of `combined|combined-audio-feed|per-track|per-track-audio-feed`),
//! `MF_ST_ROUNDS` (default 3), `MF_ST_SCEN` (comma list of `s30|s300|d300`), `MF_ST_VERIFY` (`none|frames`: decode the clips of the first round and check the
//! pictures against the INDEPENDENT expectation of T and X; default `frames`).
mod common;

use replay_engine::synth::SynthProvider;
use replay_engine::verify::{ExpectedFrames, check_range, read_frames};
use replay_engine::{AudioMode, Engine, ExportStrategy, SaveReport};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn parse_mode(s: &str) -> AudioMode {
    match s.trim() {
        "combined" => AudioMode::Combined,
        "combined-audio-feed" => AudioMode::CombinedAudioFeed,
        "per-track" => AudioMode::PerTrack,
        "per-track-audio-feed" => AudioMode::PerTrackAudioFeed,
        other => panic!("unknown audio mode {other}"),
    }
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_string())
}

fn wait_until(engine: &Engine, secs: f64) {
    let at = engine.origin() + Duration::from_secs_f64(secs);
    while Instant::now() < at {
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Observation {
    round: usize,
    mode: AudioMode,
    scenario: &'static str,
    k: usize,
    t_accept_axis_ms: u64,
    visible_ms: Option<u64>,
    rep: SaveReport,
}

fn stable_hash(text: &str) -> u64 {
    replay_engine::isobmff::fnv1a(text.as_bytes())
}

#[test]
#[ignore = "real FFmpeg, 15-40 minutes; scripts/measure-save-time.ps1"]
fn the_time_of_a_save_stage_by_stage_for_the_audio_modes_interleaved() {
    let modes: Vec<AudioMode> = env_or("MF_ST_MODES", "combined,per-track-audio-feed")
        .split(',')
        .map(parse_mode)
        .collect();
    let rounds: usize = env_or("MF_ST_ROUNDS", "3").parse().expect("rounds");
    let scenarios: Vec<String> = env_or("MF_ST_SCEN", "s30,s300,d300")
        .split(',')
        .map(|s| s.trim().to_string())
        .collect();
    let verify_frames = env_or("MF_ST_VERIFY", "frames") == "frames";
    let work = common::work_dir("savetime");
    let library = work.join("Library");
    let clips = library.join("Clips");
    std::fs::create_dir_all(&clips).expect("clips");
    let call_log = work.join("calls.log");
    let mut cfg = common::config(&work.join("buffer"), &library, &call_log);
    cfg.history = Duration::from_secs(300);
    cfg.max_bytes = 1536 * 1024 * 1024;
    cfg.max_segments = 500;
    cfg.export_budget_bytes = 8 * 1024 * 1024 * 1024;
    cfg.strategy = ExportStrategy::Exact;
    cfg.max_saves = 4;
    let plan_text = format!(
        "modes={:?} rounds={rounds} scenarios={scenarios:?} verify_frames={verify_frames} history_s=300 profile=1080p60-h264-nvenc-20000kbps-3xaac noise_rows=270\n",
        modes.iter().map(|m| m.name()).collect::<Vec<_>>()
    );
    std::fs::write(
        work.join("run.txt"),
        format!(
            "{plan_text}plan_hash={:016x}\nstart_unix={}\n",
            stable_hash(&plan_text),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs())
        ),
    )
    .expect("run.txt");
    println!("PLAN {plan_text}");
    let session_id = 41u8;
    let (prov, _ctl) = SynthProvider::new(1920, 1080, 60, 3, None, Duration::from_millis(1500), 40);
    let prov = prov.with_noise_rows(270).with_session(session_id);
    let engine = Engine::start(cfg.clone(), Box::new(prov)).expect("start");

    // the library poller: the first instant each published file is seen in the clips folder
    let seen: Arc<Mutex<HashMap<String, Instant>>> = Arc::new(Mutex::new(HashMap::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let poller = {
        let (seen, stop, dir) = (Arc::clone(&seen), Arc::clone(&stop), clips.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    for e in rd.flatten() {
                        let n = e.file_name().to_string_lossy().to_string();
                        if n.ends_with(".mp4") && !n.starts_with('.') {
                            seen.lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .entry(n)
                                .or_insert_with(Instant::now);
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        })
    };

    // fill the history (and a little more: T of the first save must have a full 300 s behind it)
    wait_until(
        &engine,
        env_or("MF_ST_FILL_S", "306").parse().expect("fill"),
    );
    let mut obs: Vec<Observation> = Vec::new();
    let origin = engine.origin();
    let mut slog = std::fs::File::create(work.join("engine-stats.csv")).expect("engine-stats.csv");
    writeln!(slog, "t_ms,state,frames_written,fragments_accepted,fragments_rejected,segments,pinned,active_saves,pending_deletes,bytes").expect("w");
    let mut to_verify: Vec<(
        std::path::PathBuf,
        common::judge::Claim,
        &'static str,
        usize,
        usize,
    )> = Vec::new();
    for round in 0..rounds {
        // rotate the order of the variants from round to round
        for step in 0..modes.len() {
            let mode = modes[(step + round) % modes.len()];
            engine.set_audio_mode_for_test(mode);
            for sc in &scenarios {
                let plan: Vec<(u64, f64)> = match sc.as_str() {
                    "s30" => vec![(30, 0.0)],
                    "s300" => vec![(300, 0.0)],
                    "d300" => vec![(300, 0.0), (300, 10.0)],
                    other => panic!("unknown scenario {other}"),
                };
                let scen: &'static str = match sc.as_str() {
                    "s30" => "s30",
                    "s300" => "s300",
                    _ => "d300",
                };
                let base = Instant::now();
                let mut handles = Vec::new();
                for (k, (len_s, offset_s)) in plan.iter().enumerate() {
                    let at = base + Duration::from_secs_f64(*offset_s);
                    while Instant::now() < at {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    let accepted = Instant::now();
                    let h = engine
                        .request_save(accepted, Duration::from_secs(*len_s), &clips)
                        .expect("request");
                    // everything the judge expects is written down NOW, from this test's own clock
                    let claim = common::judge::Claim {
                        id: h.id.0,
                        session: session_id,
                        t_us: accepted.duration_since(origin).as_micros() as u64,
                        requested_us: len_s * 1_000_000,
                        history_start_us: 0,
                        fps: 60,
                        tracks: 3,
                    };
                    assert_eq!(h.t_us, claim.t_us, "T is bound at the acceptance");
                    handles.push((k, accepted, h, claim));
                }
                for (k, accepted, h, claim) in handles {
                    let rep =
                        wait_sampled(&engine, &h, Duration::from_secs(900), &mut slog, origin);
                    let t_axis = accepted.saturating_duration_since(origin).as_millis() as u64;
                    let visible = rep.path.as_ref().and_then(|p| p.file_name()).and_then(|n| {
                        seen.lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(&n.to_string_lossy().to_string())
                            .map(|i| i.saturating_duration_since(accepted).as_millis() as u64)
                    });
                    println!(
                        "SAVE round={round} mode={} scen={scen} k={k} T={}us X={}us ready_ms={} marks={:?} failure={:?}",
                        mode.name(),
                        rep.t_us,
                        rep.x_us,
                        rep.ready_ms,
                        rep.marks,
                        rep.failure
                    );
                    if verify_frames && round == 0 && rep.failure.is_none() {
                        // kept until the end of the series: decoding a 750 MB clip loads the machine and must not run beside the saves being measured
                        to_verify.push((rep.path.clone().expect("clip"), claim, scen, k, step));
                        println!("KEEP {:?}", rep.path);
                    }
                    obs.push(Observation {
                        round,
                        mode,
                        scenario: scen,
                        k,
                        t_accept_axis_ms: t_axis,
                        visible_ms: visible,
                        rep,
                    });
                }
                // clips that are not kept for verification are deleted (a 300 s clip is 750 MB)
                for o in obs.iter().rev().take(plan.len()) {
                    if !to_verify
                        .iter()
                        .any(|(p, ..)| Some(p) == o.rep.path.as_ref())
                        && let Some(p) = &o.rep.path
                    {
                        let _ = std::fs::remove_file(p);
                    }
                }
                std::thread::sleep(Duration::from_secs(8));
            }
        }
    }
    let stats = engine.stats();
    println!("CONTINUITY {stats:?}");
    // the verification of the kept clips (round 0), against the claim written at each acceptance, after all saves
    for (path, claim, scen, k, step) in &to_verify {
        let frames = read_frames(&cfg.ffmpeg, path, Some(&call_log)).expect("decode");
        let e = claim.expectation();
        let c = check_range(
            &frames,
            ExpectedFrames {
                session: session_id,
                first: e.first as u32,
                count: e.count as u32,
            },
        );
        println!(
            "VERIFY mode-step={step} scen={scen} k={k} T={} us X={} us {c:?}",
            e.t_us, e.x_us
        );
        let _ = std::fs::remove_file(path);
        assert!(c.exact, "the clip is not exact: {c:?}");
    }
    stop.store(true, Ordering::SeqCst);
    let _ = poller.join();
    write_csv(&work, &obs);
    let st = engine.stop(Duration::from_secs(30));
    assert_eq!(st.leftover_files, 0);
    assert_eq!(stats.encoder_starts, 1, "one encoder for the whole series");
    assert!(obs.iter().all(|o| o.rep.failure.is_none()), "a save failed");
}

fn sample_engine(engine: &Engine, log: &mut std::fs::File, origin: Instant) {
    let s = engine.stats();
    writeln!(
        log,
        "{},{:?},{},{},{},{},{},{},{},{}",
        origin.elapsed().as_millis(),
        engine.state(),
        s.frames_written,
        s.fragments_accepted,
        s.fragments_rejected,
        s.segments,
        s.pinned_segments,
        s.active_saves,
        s.pending_deletes,
        s.bytes
    )
    .expect("w");
}

/// Waits for a save and writes the state of the engine once a second, so that a fault of the live session during a save can be placed in time.
fn wait_sampled(
    engine: &Engine,
    h: &replay_engine::SaveHandle,
    limit: Duration,
    log: &mut std::fs::File,
    origin: Instant,
) -> SaveReport {
    let end = Instant::now() + limit;
    let mut next = Instant::now();
    loop {
        if let Some(r) = h.try_report() {
            sample_engine(engine, log, origin);
            return r;
        }
        if Instant::now() >= next {
            sample_engine(engine, log, origin);
            next += Duration::from_secs(1);
        }
        assert!(Instant::now() < end, "the save did not finish in {limit:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn write_csv(work: &Path, obs: &[Observation]) {
    let mut saves = std::fs::File::create(work.join("saves.csv")).expect("saves.csv");
    let mut stages = std::fs::File::create(work.join("stages.csv")).expect("stages.csv");
    writeln!(saves, "round,mode,scenario,k,save,session,t_axis_ms,t_us,x_us,ready_ms,visible_ms,pinned_ms,started_ms,tail_ready_ms,planned_ms,processed_ms,published_ms,export_ms,processes,bytes,ok").expect("w");
    writeln!(stages, "round,mode,scenario,k,save,session,tag,pid,started_ms,wall_ms,cpu_user_ms,cpu_kernel_ms,read_bytes,write_bytes,fed_bytes,feed_prepare_ms,feed_blocked_ms,ok").expect("w");
    let o = |v: Option<u64>| v.map_or(String::new(), |x| x.to_string());
    for ob in obs {
        let r = &ob.rep;
        writeln!(
            saves,
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            ob.round,
            ob.mode.name(),
            ob.scenario,
            ob.k,
            r.id.0,
            r.session.0,
            ob.t_accept_axis_ms,
            r.t_us,
            r.x_us,
            r.ready_ms,
            o(ob.visible_ms),
            o(r.marks.pinned_ms),
            o(r.marks.started_ms),
            o(r.marks.tail_ready_ms),
            o(r.marks.planned_ms),
            o(r.marks.processed_ms),
            o(r.marks.published_ms),
            r.export_ms,
            r.processes,
            r.bytes,
            r.failure.is_none()
        )
        .expect("w");
        for s in &r.stages {
            writeln!(
                stages,
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                ob.round,
                ob.mode.name(),
                ob.scenario,
                ob.k,
                s.save,
                s.session,
                s.tag,
                s.pid,
                s.started_ms,
                s.wall_ms,
                s.cpu_user_ms,
                s.cpu_kernel_ms,
                s.read_bytes,
                s.write_bytes,
                s.fed_bytes,
                s.feed_prepare_ms,
                s.feed_blocked_ms,
                s.ok
            )
            .expect("w");
        }
    }
}

#[allow(dead_code)]
fn unused(_: PathBuf) {}

/// The audio modes must give the SAME clip: two saves of one command moment (same `T`, same `X`) in different modes are compared stream by stream
/// (`streamhash` of the packets as stored: video and every audio track). Any difference is a failure of the candidate, not a result.
#[test]
#[ignore = "real FFmpeg, ~3 minutes; scripts/measure-save-time.ps1 -Equivalence"]
fn every_audio_mode_gives_the_same_streams_for_the_same_command_moment() {
    let work = common::work_dir("equiv");
    let library = work.join("Library");
    let clips = library.join("Clips");
    std::fs::create_dir_all(&clips).expect("clips");
    let call_log = work.join("calls.log");
    let mut cfg = common::config(&work.join("buffer"), &library, &call_log);
    cfg.history = Duration::from_secs(120);
    cfg.strategy = ExportStrategy::Exact;
    let (prov, _ctl) = SynthProvider::new(1920, 1080, 60, 3, None, Duration::from_millis(1500), 40);
    let engine = Engine::start(
        cfg.clone(),
        Box::new(prov.with_noise_rows(270).with_session(41)),
    )
    .expect("start");
    wait_until(&engine, env_or("MF_ST_FILL_S", "70").parse().expect("fill"));
    // T inside an open fragment (the frame boundary case): not on a second boundary
    let accepted = Instant::now();
    let modes = [
        AudioMode::Combined,
        AudioMode::CombinedAudioFeed,
        AudioMode::PerTrack,
        AudioMode::PerTrackAudioFeed,
    ];
    let mut reps = Vec::new();
    for m in modes {
        engine.set_audio_mode_for_test(m);
        let h = engine
            .request_save(accepted, Duration::from_secs(60), &clips)
            .expect("request");
        reps.push((m, h));
    }
    let mut hashes: Vec<(AudioMode, String)> = Vec::new();
    for (m, h) in reps {
        let rep = h.wait(Duration::from_secs(300)).expect("report");
        assert!(rep.failure.is_none(), "{m:?}: {rep:?}");
        assert_eq!(rep.audio_mode, Some(m));
        let path = rep.path.clone().expect("clip");
        let out = std::process::Command::new(&cfg.ffmpeg)
            .args(["-v", "error", "-nostdin", "-i"])
            .arg(&path)
            .args([
                "-map",
                "0",
                "-c",
                "copy",
                "-f",
                "streamhash",
                "-hash",
                "md5",
                "-",
            ])
            .output()
            .expect("streamhash");
        assert!(out.status.success());
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        println!(
            "STREAMHASH {} T={}us X={}us\n{text}",
            m.name(),
            rep.t_us,
            rep.x_us
        );
        hashes.push((m, text));
    }
    let (m0, h0) = &hashes[0];
    // the audio streams (every track) must be identical in every mode; the video of the boundary pieces comes from a hardware encoder and is compared too
    for (m, h) in &hashes[1..] {
        let audio = |t: &str| {
            t.lines()
                .filter(|l| {
                    l.contains("/a/")
                        || l.starts_with("1,a")
                        || l.starts_with("2,a")
                        || l.starts_with("3,a")
                        || l.starts_with("4,a")
                })
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            audio(h),
            audio(h0),
            "the audio of {m:?} differs from {m0:?}"
        );
        assert_eq!(h, h0, "a stream of {m:?} differs from {m0:?}");
    }
    let st = engine.stop(Duration::from_secs(20));
    assert_eq!(st.leftover_files, 0);
}

/// Task 052 diagnostic: where the time of ONE audio track goes. The same fragments of a live session are fed to ffmpeg with the audio process of the engine and
/// with simplified variants (decode only, decode+filter, decode+filter+encode to null, the same from a file instead of a pipe). Wall time and CPU are read from the
/// Job Object of each run. Nothing here changes the product; it only says what limits the stage.
#[test]
#[ignore = "real FFmpeg, ~3 minutes; scripts/measure-save-time.ps1 -Target measure -Filter audio_stage_anatomy"]
fn audio_stage_anatomy_of_one_track() {
    let work = common::work_dir("anatomy");
    let library = work.join("Library");
    std::fs::create_dir_all(&library).expect("library");
    let call_log = work.join("calls.log");
    let mut cfg = common::config(&work.join("buffer"), &library, &call_log);
    cfg.history = Duration::from_secs(90);
    cfg.strategy = ExportStrategy::Exact;
    let (prov, _ctl) = SynthProvider::new(1920, 1080, 60, 3, None, Duration::from_millis(1500), 40);
    let engine = Engine::start(
        cfg.clone(),
        Box::new(prov.with_noise_rows(270).with_session(41)),
    )
    .expect("start");
    wait_until(&engine, 62.0);
    let dir = engine.dir().to_path_buf();
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .expect("dir")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("seg_") && n.ends_with(".m4s"))
        .collect();
    names.sort();
    // the closed fragments only: not the newest two
    let n = names.len();
    assert!(n > 20, "fragments: {names:?}");
    let frag_names = &names[..n - 2];
    let init = std::fs::read(dir.join("init.mp4")).expect("init");
    let mut stream: Vec<u8> = init.clone();
    for f in frag_names {
        stream.extend(std::fs::read(dir.join(f)).expect("fragment"));
    }
    let input_file = work.join("input.mp4");
    std::fs::write(&input_file, &stream).expect("input");
    println!(
        "ANATOMY fragments={} bytes={} seconds~={}",
        frag_names.len(),
        stream.len(),
        frag_names.len()
    );
    let afilter = "[0:a:0]atrim=start_sample=1234:end_sample=2800000,asetpts=N/48000/TB[a0]";
    let variants: Vec<(&str, bool, Vec<&str>)> = vec![
        (
            "decode-only-pipe",
            true,
            vec![
                "-f", "mp4", "-i", "pipe:0", "-map", "0:a:0", "-f", "null", "-",
            ],
        ),
        (
            "decode-only-file",
            false,
            vec!["-i", "INPUT", "-map", "0:a:0", "-f", "null", "-"],
        ),
        (
            "decode-filter-pipe",
            true,
            vec![
                "-f",
                "mp4",
                "-i",
                "pipe:0",
                "-vn",
                "-filter_complex",
                afilter,
                "-map",
                "[a0]",
                "-f",
                "null",
                "-",
            ],
        ),
        (
            "decode-filter-encode-null-pipe",
            true,
            vec![
                "-f",
                "mp4",
                "-i",
                "pipe:0",
                "-vn",
                "-filter_complex",
                afilter,
                "-map",
                "[a0]",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-f",
                "null",
                "-",
            ],
        ),
        (
            "engine-like-pipe",
            true,
            vec![
                "-f",
                "mp4",
                "-i",
                "pipe:0",
                "-vn",
                "-filter_complex",
                afilter,
                "-map",
                "[a0]",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-movflags",
                "+faststart",
                "-f",
                "mp4",
                "-y",
                "OUT",
            ],
        ),
        (
            "engine-like-file-input",
            false,
            vec![
                "-i",
                "INPUT",
                "-vn",
                "-filter_complex",
                afilter,
                "-map",
                "[a0]",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-movflags",
                "+faststart",
                "-f",
                "mp4",
                "-y",
                "OUT",
            ],
        ),
        (
            "encode-only-synthetic",
            false,
            vec![
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=60",
                "-ac",
                "2",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-f",
                "null",
                "-",
            ],
        ),
        (
            "candidate-aac_coder-fast-NOT-ADOPTED",
            true,
            vec![
                "-f",
                "mp4",
                "-i",
                "pipe:0",
                "-vn",
                "-filter_complex",
                afilter,
                "-map",
                "[a0]",
                "-c:a",
                "aac",
                "-aac_coder",
                "fast",
                "-b:a",
                "128k",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-f",
                "null",
                "-",
            ],
        ),
        (
            "candidate-aac_coder-twoloop-explicit",
            true,
            vec![
                "-f",
                "mp4",
                "-i",
                "pipe:0",
                "-vn",
                "-filter_complex",
                afilter,
                "-map",
                "[a0]",
                "-c:a",
                "aac",
                "-aac_coder",
                "twoloop",
                "-b:a",
                "128k",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-f",
                "null",
                "-",
            ],
        ),
        (
            "engine-like-pipe-threads1",
            true,
            vec![
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-f",
                "mp4",
                "-i",
                "pipe:0",
                "-vn",
                "-filter_complex",
                afilter,
                "-map",
                "[a0]",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-f",
                "null",
                "-",
            ],
        ),
    ];
    for (name, via_pipe, args) in variants {
        for rep in 0..2 {
            let out = work.join(format!("{name}-{rep}.m4a"));
            let args: Vec<std::ffi::OsString> = args
                .iter()
                .map(|a| match *a {
                    "INPUT" => input_file.clone().into_os_string(),
                    "OUT" => out.clone().into_os_string(),
                    other => other.into(),
                })
                .collect();
            let job = proc_job::Job::new_kill_on_close().expect("job");
            let mut cmd = std::process::Command::new(&cfg.ffmpeg);
            cmd.args(["-hide_banner", "-nostdin", "-nostats", "-loglevel", "info"]);
            if via_pipe || args.iter().any(|a| a == "INPUT") {
                // the engine strips the edit lists of the init segment; the diagnostic ignores them instead
                cmd.args(["-ignore_editlist", "1"]);
            }
            cmd.args(&args);
            let errfile = work.join(format!("{name}-{rep}.err"));
            cmd.stdin(if via_pipe {
                std::process::Stdio::piped()
            } else {
                std::process::Stdio::null()
            })
            .stdout(std::process::Stdio::null())
            .stderr(std::fs::File::create(&errfile).expect("err"));
            let t0 = Instant::now();
            let mut child = proc_job::spawn_in_job(&job, &mut cmd).expect("spawn");
            if via_pipe {
                let mut w = child.stdin.take().expect("stdin");
                let data = &stream;
                let _ = std::io::Write::write_all(&mut w, data);
            }
            let status = child.wait().expect("wait");
            let wall = t0.elapsed().as_millis();
            let a = job.accounting().unwrap_or_default();
            let err = std::fs::read_to_string(&errfile).unwrap_or_default();
            let audio_kib = err
                .rsplit("audio:")
                .next()
                .and_then(|s| s.split("KiB").next())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            assert!(
                audio_kib > 100,
                "the variant {name} produced no audio ({audio_kib} KiB): {}",
                err.lines().rev().take(3).collect::<Vec<_>>().join(" | ")
            );
            println!(
                "ANATOMY {name} rep={rep} audio_kib={audio_kib} exit={:?} wall_ms={wall} cpu_ms={} (user {} kernel {}) read_mb={} write_mb={}",
                status.code(),
                a.user_ms + a.kernel_ms,
                a.user_ms,
                a.kernel_ms,
                a.read_bytes / 1_000_000,
                a.write_bytes / 1_000_000
            );
        }
    }
    let st = engine.stop(Duration::from_secs(20));
    assert_eq!(st.leftover_files, 0);
}

/// Judges one finished clip against the claim recorded at its acceptance: video and all three ordered tracks, independent of the report.
fn judge_clip(
    cfg: &replay_engine::EngineConfig,
    call_log: &Path,
    claim: &common::judge::Claim,
    rep: &SaveReport,
) -> common::judge::Evidence {
    let path = rep.path.clone().expect("clip");
    let frames = read_frames(&cfg.ffmpeg, &path, Some(call_log)).expect("decode pictures");
    let pcm = replay_engine::verify::decode_audio(
        &cfg.ffmpeg,
        &path,
        3,
        path.parent().expect("dir"),
        false,
        Some(call_log),
    )
    .expect("decode audio");
    common::judge::judge(
        claim,
        &common::judge::Observation {
            frames: &frames,
            pcm: &pcm,
            delay: 0,
            report_t_us: rep.t_us,
            report_x_us: rep.x_us,
        },
    )
}

/// Task 052: after two overlapping 300 s exports the session is still recording. The generator keeps running for at least 15 s after the LATER success
/// (bounded), a unique marker is switched on at that moment, and a third 15 s clip is saved without stopping the session. That clip is decoded and judged
/// against its own independently recorded command; it must hold only new material (marker, numbers above both earlier clips), the accepted-fragment counter must
/// have risen and the history encoder must never have restarted.
#[test]
#[ignore = "real FFmpeg, ~10 minutes; scripts/measure-save-time.ps1 -Filter continuity"]
fn the_session_keeps_recording_after_two_exports_and_a_third_clip_holds_new_material() {
    let work = common::work_dir("continuity");
    let library = work.join("Library");
    let clips = library.join("Clips");
    std::fs::create_dir_all(&clips).expect("clips");
    let call_log = work.join("calls.log");
    let mut cfg = common::config(&work.join("buffer"), &library, &call_log);
    cfg.history = Duration::from_secs(300);
    cfg.max_bytes = 1536 * 1024 * 1024;
    cfg.max_segments = 500;
    cfg.export_budget_bytes = 8 * 1024 * 1024 * 1024;
    cfg.strategy = ExportStrategy::Exact;
    let session = 52u8;
    let (prov, ctl) = SynthProvider::new(1920, 1080, 60, 3, None, Duration::from_millis(1500), 51);
    let engine = Engine::start(
        cfg.clone(),
        Box::new(prov.with_noise_rows(270).with_session(session)),
    )
    .expect("start");
    let origin = engine.origin();
    let claim = |id: u64, accepted: Instant, requested_s: u64| common::judge::Claim {
        id,
        session,
        t_us: accepted.duration_since(origin).as_micros() as u64,
        requested_us: requested_s * 1_000_000,
        history_start_us: 0,
        fps: 60,
        tracks: 3,
    };
    wait_until(&engine, 306.0);
    let pid0 = engine.stats().encoder_pid;
    // two 300 s saves, 10 s apart
    let a1 = Instant::now();
    let c1 = claim(1, a1, 300);
    let h1 = engine
        .request_save(a1, Duration::from_secs(300), &clips)
        .expect("save 1");
    assert_eq!(
        h1.t_us, c1.t_us,
        "T of command 1 is bound at the acceptance"
    );
    std::thread::sleep(Duration::from_secs(10));
    let a2 = Instant::now();
    let c2 = claim(2, a2, 300);
    let h2 = engine
        .request_save(a2, Duration::from_secs(300), &clips)
        .expect("save 2");
    assert_eq!(h2.t_us, c2.t_us);
    // completion order is what it is: wait for both, remember when each finished
    let (mut done1, mut done2) = (None, None);
    let mut rep1 = None;
    let mut rep2 = None;
    let deadline = Instant::now() + Duration::from_secs(600);
    while (rep1.is_none() || rep2.is_none()) && Instant::now() < deadline {
        if rep1.is_none()
            && let Some(r) = h1.try_report()
        {
            done1 = Some(Instant::now());
            rep1 = Some(r);
        }
        if rep2.is_none()
            && let Some(r) = h2.try_report()
        {
            done2 = Some(Instant::now());
            rep2 = Some(r);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let r1 = rep1.expect("report 1 in time");
    let r2 = rep2.expect("report 2 in time");
    let later = done1.max(done2).expect("both done");
    println!(
        "CONTINUITY exports: ready1={} ms ready2={} ms (from their own T), completion order: {}",
        r1.ready_ms,
        r2.ready_ms,
        if done1 < done2 {
            "1 then 2"
        } else {
            "2 then 1"
        }
    );
    assert!(
        r1.failure.is_none() && r2.failure.is_none(),
        "{r1:?} {r2:?}"
    );
    let after_exports = engine.stats();
    // the source goes on: mark everything from now on with a unique marker, keep recording at least 15 s after the later success (bounded)
    let marker_from = ctl.set_marker(201);
    let until = later + Duration::from_secs(15);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    let a3 = Instant::now();
    let c3 = claim(3, a3, 15);
    let h3 = engine
        .request_save(a3, Duration::from_secs(15), &clips)
        .expect("save 3 is accepted after the two exports");
    assert_eq!(h3.t_us, c3.t_us);
    let r3 = h3.wait(Duration::from_secs(180)).expect("report 3");
    assert!(r3.failure.is_none(), "{r3:?}");
    let after_third = engine.stats();
    println!(
        "CONTINUITY third: ready={} ms; fragments_accepted {} -> {}; frames_written {} -> {}; encoder_pid {:?} -> {:?}; encoder_starts {}",
        r3.ready_ms,
        after_exports.fragments_accepted,
        after_third.fragments_accepted,
        after_exports.frames_written,
        after_third.frames_written,
        pid0,
        after_third.encoder_pid,
        after_third.encoder_starts
    );
    assert!(
        after_third.fragments_accepted > after_exports.fragments_accepted,
        "the accepted-fragment counter rises"
    );
    assert_eq!(
        (after_third.encoder_starts, after_third.encoder_pid),
        (1, pid0),
        "the history encoder never restarted"
    );
    // judge all three clips on their own claims (independent of the reports)
    let mut verdicts = Vec::new();
    for (c, r) in [(&c1, &r1), (&c2, &r2), (&c3, &r3)] {
        let v = judge_clip(&cfg, &call_log, c, r);
        println!(
            "JUDGE clip {} T={} us X={} us: {v:?}",
            c.id,
            c.t_us,
            c.expectation().x_us
        );
        verdicts.push(v);
    }
    // the third clip: only new material - every picture carries the new marker and a number above everything the first two clips contained
    let third = r3.path.clone().expect("third clip");
    let frames3 = read_frames(&cfg.ffmpeg, &third, Some(&call_log)).expect("decode third");
    let max_earlier = [&c1, &c2]
        .iter()
        .map(|c| {
            let e = c.expectation();
            e.first + e.count - 1
        })
        .max()
        .expect("max");
    let n3 = frames3.len();
    let min3 = frames3
        .iter()
        .filter_map(|f| f.index)
        .min()
        .expect("numbers");
    let with_marker = frames3.iter().filter(|f| f.marker == Some(201)).count();
    println!(
        "CONTINUITY third clip: {n3} pictures, lowest number {min3}, newest earlier number {max_earlier}, marker 201 on {with_marker}, marker set from slot {marker_from}"
    );
    assert!(
        u64::from(min3) > max_earlier,
        "the third clip holds only material newer than both earlier clips"
    );
    assert!(with_marker > 0, "the new marker is in the third clip");
    let st = engine.stop(Duration::from_secs(30));
    assert_eq!(st.leftover_files, 0);
    for p in [&r1.path, &r2.path, &r3.path].into_iter().flatten() {
        let _ = std::fs::remove_file(p);
    }
    assert!(
        verdicts.iter().all(common::judge::Evidence::is_pass),
        "{verdicts:#?}"
    );
}
