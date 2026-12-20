//! Task 051: failures on REAL files of a running session (real FFmpeg/NVENC, synthetic generator, nothing captured). Every failure must be reported as
//! what it is (never as an incomplete buffer), leave nothing half-written in the library folder, release its pins, and leave the engine able to save
//! what is still intact.
mod common;

use replay_engine::synth::{SynthControl, SynthProvider};
use replay_engine::{Cause, Engine, EngineConfig, ExportStrategy};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Rig {
    clips: PathBuf,
    call_log: PathBuf,
    cfg: EngineConfig,
}

fn rig(tag: &str, history_s: u64) -> Rig {
    let work = common::work_dir(tag);
    let library = work.join("Library");
    let clips = library.join("Clips");
    std::fs::create_dir_all(&clips).expect("clips");
    let call_log = work.join("calls.log");
    let mut cfg = common::config(&work.join("buffer"), &library, &call_log);
    cfg.history = Duration::from_secs(history_s);
    cfg.strategy = ExportStrategy::Exact;
    cfg.width = 640;
    cfg.height = 360;
    cfg.video_kbps = 4000;
    Rig {
        clips,
        call_log,
        cfg,
    }
}

fn start(r: &Rig, slots: u64) -> (Engine, Arc<SynthControl>) {
    let (prov, ctl) = SynthProvider::new(
        640,
        360,
        60,
        3,
        Some(slots),
        Duration::from_millis(1200),
        13,
    );
    let e = Engine::start(r.cfg.clone(), Box::new(prov.with_noise_rows(90))).expect("start");
    (e, ctl)
}

fn wait_until(engine: &Engine, secs: f64) {
    let at = engine.origin() + Duration::from_secs_f64(secs);
    while Instant::now() < at {
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn library_names(r: &Rig) -> Vec<String> {
    std::fs::read_dir(&r.clips)
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn ffmpeg_processes() -> usize {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq ffmpeg.exe", "/NH"])
        .output()
        .expect("tasklist");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.to_ascii_lowercase().contains("ffmpeg.exe"))
        .count()
}

fn frames_of(r: &Rig, path: &std::path::Path) -> replay_engine::verify::SequenceCheck {
    let f =
        replay_engine::verify::read_frames(&r.cfg.ffmpeg, path, Some(&r.call_log)).expect("decode");
    replay_engine::verify::check_sequence(&f)
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn a_damaged_fragment_fails_the_save_that_needs_it_and_only_that_one() {
    let r = rig("fail-damaged", 30);
    let (engine, _ctl) = start(&r, 60 * 40);
    wait_until(&engine, 25.0);
    // the bytes of fragment 12 are damaged in place (same size, same name): only the checksum of the watcher can tell
    let path = engine.dir().join("seg_00000012.m4s");
    let mut b = std::fs::read(&path).expect("fragment");
    let mid = b.len() / 2;
    for x in &mut b[mid..mid + 2048] {
        *x ^= 0xA5;
    }
    std::fs::write(&path, &b).expect("damage");
    let t1 = engine.origin() + Duration::from_secs(20);
    let bad = engine
        .request_save(t1, Duration::from_secs(10), &r.clips)
        .expect("accepted")
        .wait(Duration::from_secs(120))
        .expect("report");
    println!("DAMAGED {bad:?}");
    assert!(
        bad.failure
            .as_deref()
            .is_some_and(|f| f.starts_with("fragment-changed")),
        "{bad:?}"
    );
    assert_eq!(
        bad.cause,
        Cause::ExportFailed,
        "a failure is never an incomplete buffer"
    );
    assert!(bad.path.is_none());
    assert!(library_names(&r).is_empty(), "{:?}", library_names(&r));
    // a range that does not touch fragment 12 (nor its pre-roll) is exact
    let t2 = engine.origin() + Duration::from_secs(25);
    let good = engine
        .request_save(t2, Duration::from_secs(10), &r.clips)
        .expect("accepted")
        .wait(Duration::from_secs(120))
        .expect("report");
    println!("DAMAGED-OK {good:?}");
    assert!(good.failure.is_none(), "{good:?}");
    let seq = frames_of(&r, good.path.as_ref().expect("clip"));
    assert_eq!(
        (seq.first, seq.last, seq.frames),
        (Some(900), Some(1499), 600),
        "{seq:?}"
    );
    assert_eq!(
        (seq.gaps, seq.repeats, seq.unreadable, seq.out_of_order),
        (0, 0, 0, 0)
    );
    let st = engine.stats();
    assert_eq!((st.pinned_segments, st.active_saves), (0, 0), "{st:?}");
    assert_eq!(st.encoder_starts, 1);
    let names = library_names(&r);
    assert!(names.len() == 1 && !names[0].starts_with('.'), "{names:?}");
    engine.stop(Duration::from_secs(10));
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn a_lost_index_and_a_damaged_init_file_do_not_stop_a_running_session() {
    let r = rig("fail-index", 30);
    let (engine, _ctl) = start(&r, 60 * 40);
    wait_until(&engine, 14.0);
    let index = engine.dir().join("index.mfri");
    assert!(index.exists(), "the index exists while the session runs");
    std::fs::remove_file(&index).expect("remove index");
    // the init file on disk is not what the engine uses (it keeps its verified copy): damaging it changes nothing for a save
    std::fs::write(engine.dir().join("init.mp4"), b"not an init segment").expect("damage init");
    wait_until(&engine, 18.0);
    assert!(
        index.exists(),
        "the index is written again by the next change"
    );
    let rep = engine
        .request_save(
            engine.origin() + Duration::from_secs(16),
            Duration::from_secs(8),
            &r.clips,
        )
        .expect("accepted")
        .wait(Duration::from_secs(120))
        .expect("report");
    println!("INDEX {rep:?}");
    assert!(rep.failure.is_none() && rep.complete, "{rep:?}");
    let seq = frames_of(&r, rep.path.as_ref().expect("clip"));
    assert_eq!(
        (seq.first, seq.last, seq.frames),
        (Some(480), Some(959), 480),
        "{seq:?}"
    );
    assert_eq!(
        (seq.gaps, seq.repeats, seq.unreadable, seq.out_of_order),
        (0, 0, 0, 0)
    );
    assert_eq!(engine.stats().encoder_starts, 1);
    let stop = engine.stop(Duration::from_secs(10));
    assert_eq!(stop.leftover_files, 0);
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn a_folder_that_cannot_be_written_fails_the_save_cleanly_and_the_next_one_works() {
    let r = rig("fail-write", 30);
    let (engine, _ctl) = start(&r, 60 * 30);
    wait_until(&engine, 16.0);
    // the output "folder" is below a regular file: it can never be created
    let blocker = r.clips.join("blocker.txt");
    std::fs::write(&blocker, b"x").expect("blocker");
    let refused = engine
        .request_save(
            engine.origin() + Duration::from_secs(14),
            Duration::from_secs(6),
            &blocker.join("below"),
        )
        .expect("accepted")
        .wait(Duration::from_secs(60))
        .expect("report");
    println!("WRITE {refused:?}");
    assert!(
        refused.failure.is_some() && refused.path.is_none(),
        "{refused:?}"
    );
    assert_eq!(refused.cause, Cause::ExportFailed);
    let st = engine.stats();
    assert_eq!((st.pinned_segments, st.active_saves), (0, 0), "{st:?}");
    assert_eq!(library_names(&r), vec!["blocker.txt".to_string()]);
    let ok = engine
        .request_save(
            engine.origin() + Duration::from_secs(15),
            Duration::from_secs(6),
            &r.clips,
        )
        .expect("accepted")
        .wait(Duration::from_secs(60))
        .expect("report");
    assert!(ok.failure.is_none() && ok.complete, "{ok:?}");
    engine.stop(Duration::from_secs(10));
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn closing_during_an_exact_save_cancels_it_and_leaves_nothing_behind() {
    let before = ffmpeg_processes();
    let r = rig("fail-close", 60);
    let (engine, _ctl) = start(&r, 60 * 60);
    wait_until(&engine, 48.0);
    let h = engine
        .request_save(Instant::now(), Duration::from_secs(40), &r.clips)
        .expect("accepted");
    std::thread::sleep(Duration::from_millis(2500));
    let t = Instant::now();
    let stop = engine.stop(Duration::from_millis(300));
    println!("CLOSE stop took {:?}: {stop:?}", t.elapsed());
    let rep = h.wait(Duration::from_secs(30)).expect("report");
    println!("CLOSE {rep:?}");
    assert!(
        rep.failure.is_some() || rep.path.is_some(),
        "the save ends one way or the other: {rep:?}"
    );
    if rep.path.is_none() {
        assert!(
            rep.failure
                .as_deref()
                .is_some_and(|f| f.contains("cancelled")),
            "{rep:?}"
        );
    }
    assert_eq!(stop.leftover_files, 0);
    let names = library_names(&r);
    assert!(
        names
            .iter()
            .all(|n| !n.starts_with('.') && n.ends_with(".mp4")),
        "no technical file: {names:?}"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(ffmpeg_processes(), before, "no process of ours is left");
}
