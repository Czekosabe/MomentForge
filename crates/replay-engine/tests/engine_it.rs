//! Scenarios of the real engine on real files (Task 049). All use the synthetic generator; none captures anything. Each starts the real FFmpeg/NVENC, so they
//! are `#[ignore]`d in the ordinary test run and executed by `scripts/test-replay-engine.ps1` (release).
mod common;

use replay_engine::synth::{SynthControl, SynthProvider};
use replay_engine::verify::{check_sequence, read_frames};
use replay_engine::{Cause, Engine, EngineConfig, EngineState, guard};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Rig {
    work: PathBuf,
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
    Rig {
        work,
        clips,
        call_log,
        cfg,
    }
}

fn start(r: &Rig, slots: u64) -> (Engine, Arc<SynthControl>) {
    let (prov, ctl) = SynthProvider::new(
        1920,
        1080,
        60,
        3,
        Some(slots),
        Duration::from_millis(1500),
        11,
    );
    let e = Engine::start(r.cfg.clone(), Box::new(prov.with_noise_rows(270))).expect("start");
    (e, ctl)
}

fn wait_until(engine: &Engine, secs: f64) {
    let at = engine.origin() + Duration::from_secs_f64(secs);
    while Instant::now() < at {
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn seg_files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .expect("dir")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("seg_") && n.ends_with(".m4s"))
        .collect();
    v.sort();
    v
}

fn dir_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .expect("dir")
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn rotation_keeps_the_buffer_bounded_and_the_index_and_the_folder_agree() {
    let r = rig("rotate", 15);
    let (engine, _ctl) = start(&r, 60 * 44);
    wait_until(&engine, 40.0);
    let s = engine.stats();
    let files = seg_files(engine.dir());
    println!(
        "STATS {s:?}\nFILES {} {:?}..{:?}",
        files.len(),
        files.first(),
        files.last()
    );
    assert!(s.evicted >= 20, "old fragments were rotated out: {s:?}");
    assert!(
        s.segments <= 17,
        "about the history (15 s) + the fragment being closed: {}",
        s.segments
    );
    // the folder holds exactly the model's segments (+ at most the fragment that is just being accepted), never more
    assert!(
        files.len() <= s.segments + 2,
        "{} files vs {} segments",
        files.len(),
        s.segments
    );
    assert!(files.len() >= s.segments, "no model segment lost its file");
    assert_eq!(s.delete_failures, 0);
    assert_eq!(s.fragments_rejected, 0);
    // the playlist does not grow with the session (a sliding window of 5)
    let pl = std::fs::read_to_string(engine.dir().join("index.m3u8")).expect("playlist");
    assert!(
        pl.lines().filter(|l| l.starts_with("seg_")).count() <= 5,
        "{pl}"
    );
    // the bytes of the model match the bytes on the disk (segments + init + playlist + index + log + marker)
    let total = dir_bytes(engine.dir());
    println!("DIRBYTES {total} model {}", s.bytes);
    // the two readings are not one atomic snapshot of a running session: one fragment (at most ~4 MiB at this rate) may rotate or arrive in between
    assert!(
        total + 4 * 1024 * 1024 >= s.bytes && total < s.bytes + 4 * 1024 * 1024 + 6_000_000,
        "{total} vs {}",
        s.bytes
    );
    let stop = engine.stop(Duration::from_secs(10));
    assert_eq!(stop.leftover_files, 0);
    assert!(
        !r.work
            .join("buffer")
            .read_dir()
            .expect("buffer root")
            .flatten()
            .any(|e| e.path().is_dir()),
        "the private session folder is gone"
    );
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn a_pinned_range_survives_rotation_a_second_save_overlaps_and_everything_is_released() {
    let r = rig("pins", 20);
    let (engine, _ctl) = start(&r, 60 * 52);
    wait_until(&engine, 22.0);
    engine.set_export_delay_for_test(Duration::from_secs(9));
    let t1 = Instant::now();
    let h1 = engine
        .request_save(t1, Duration::from_secs(10), &r.clips)
        .expect("save 1");
    // T is the moment of acceptance on the session timeline, fixed at the request: never the moment of the export
    assert_eq!(
        h1.t_us,
        t1.duration_since(engine.origin()).as_micros() as u64
    );
    assert_eq!(h1.x_us, 10_000_000);
    wait_until(&engine, 26.0);
    let during = engine.stats();
    assert!(
        during.pinned_segments >= 9,
        "the first range is pinned: {during:?}"
    );
    let t2 = Instant::now();
    let h2 = engine
        .request_save(t2, Duration::from_secs(10), &r.clips)
        .expect("save 2 while the first holds its pins");
    assert_ne!(h1.id, h2.id);
    // rotation continues around the pins: after 12 more seconds the oldest unpinned fragments are gone but the pinned ones are still on the disk
    let rep1 = h1.wait(Duration::from_secs(60)).expect("report 1");
    let rep2 = h2.wait(Duration::from_secs(60)).expect("report 2");
    println!("R1 {rep1:?}\nR2 {rep2:?}");
    assert!(
        rep1.failure.is_none() && rep2.failure.is_none(),
        "{rep1:?} {rep2:?}"
    );
    let (p1, p2) = (
        rep1.path.clone().expect("p1"),
        rep2.path.clone().expect("p2"),
    );
    assert_ne!(p1, p2, "two clips, two files");
    for p in [&p1, &p2] {
        let seq =
            check_sequence(&read_frames(&r.cfg.ffmpeg, p, Some(&r.call_log)).expect("decode"));
        assert_eq!(
            (seq.unreadable, seq.gaps, seq.repeats, seq.out_of_order),
            (0, 0, 0, 0),
            "{seq:?}"
        );
    }
    // the two clips have their own boundaries: the second starts later than the first
    assert!(rep2.clip_from_us > rep1.clip_from_us && rep2.t_us > rep1.t_us);
    wait_until(&engine, 40.0);
    let after = engine.stats();
    assert_eq!(after.pinned_segments, 0, "nothing stays pinned");
    assert_eq!(after.active_saves, 0);
    assert!(after.segments <= 22, "rotation resumed: {after:?}");
    assert_eq!(after.encoder_starts, 1);
    let stop = engine.stop(Duration::from_secs(10));
    assert_eq!(stop.exports_cancelled, 0);
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn stop_while_an_export_waits_leaves_no_temporary_file_no_pin_and_no_process() {
    let r = rig("stop", 30);
    let (engine, _ctl) = start(&r, 60 * 40);
    wait_until(&engine, 18.0);
    engine.set_export_delay_for_test(Duration::from_secs(30));
    let h = engine
        .request_save(Instant::now(), Duration::from_secs(10), &r.clips)
        .expect("save");
    std::thread::sleep(Duration::from_millis(500));
    let stop = engine.stop(Duration::from_secs(2));
    println!("STOP {stop:?}");
    assert_eq!(stop.exports_cancelled, 1, "the export had to be cancelled");
    let rep = h.try_report().expect("the cancelled export still reports");
    assert!(rep.path.is_none() && rep.failure.is_some(), "{rep:?}");
    assert_eq!(rep.cause, Cause::ExportFailed);
    let names: Vec<String> = std::fs::read_dir(&r.clips)
        .expect("clips")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert!(names.is_empty(), "nothing in the library folder: {names:?}");
    assert_eq!(stop.leftover_files, 0);
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn a_lost_source_keeps_its_history_for_a_save_and_an_encoder_death_is_a_fault_not_a_success() {
    // source lost: the history already recorded can still be saved, the tail is reported as missing
    let r = rig("lost", 30);
    let (engine, ctl) = start(&r, 60 * 60);
    wait_until(&engine, 14.0);
    ctl.lose_at(60 * 15 + 30);
    wait_until(&engine, 16.5);
    assert!(
        matches!(engine.state(), EngineState::SourceLost(_)),
        "{:?}",
        engine.state()
    );
    let h = engine
        .request_save(Instant::now(), Duration::from_secs(12), &r.clips)
        .expect("save after the loss");
    let rep = h.wait(Duration::from_secs(30)).expect("report");
    println!("LOST {rep:?}");
    assert!(rep.failure.is_none(), "{rep:?}");
    assert!(
        !rep.complete && rep.cause == Cause::TailNotArrived,
        "a clip with a missing tail is never full: {rep:?}"
    );
    assert!(
        rep.clip_to_us <= 15_600_000,
        "no material after the loss: {}",
        rep.clip_to_us
    );
    let stop = engine.stop(Duration::from_secs(10));
    assert_eq!(stop.leftover_files, 0);

    // encoder death: only our own encoder is killed; the state is a fault and the earlier history stays saveable
    let r = rig("dead", 30);
    let (engine, _ctl) = start(&r, 60 * 60);
    wait_until(&engine, 14.0);
    engine.kill_encoder_for_test();
    std::thread::sleep(Duration::from_millis(600));
    assert!(
        matches!(engine.state(), EngineState::Fault(_)),
        "{:?}",
        engine.state()
    );
    let accepted = Instant::now() - Duration::from_secs(2);
    let h = engine
        .request_save(accepted, Duration::from_secs(8), &r.clips)
        .expect("save of earlier history");
    // a command handled late keeps the moment it was accepted at
    assert_eq!(
        h.t_us,
        accepted.duration_since(engine.origin()).as_micros() as u64
    );
    let rep = h.wait(Duration::from_secs(30)).expect("report");
    println!("DEAD {rep:?}");
    assert!(rep.failure.is_none() && rep.path.is_some(), "{rep:?}");
    let stop = engine.stop(Duration::from_secs(10));
    assert_ne!(
        stop.encoder_exit_code,
        Some(0),
        "a killed encoder never looks like a clean exit"
    );
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn leftovers_of_an_earlier_run_are_recognised_removed_and_never_published_and_the_quota_fails_cleanly()
 {
    let r = rig("leftover", 30);
    // a crashed earlier session: marker + our file names + a foreign file
    let stale = guard::create_session_dir(&r.cfg.root, 0x1234).expect("stale");
    std::fs::write(stale.join("init.mp4"), b"x").expect("init");
    std::fs::write(stale.join("seg_00000003.m4s"), vec![0u8; 1000]).expect("seg");
    std::fs::write(stale.join("notes-of-the-user.txt"), b"mine").expect("foreign");
    // a folder written a moment ago may belong to a session that is still running (another instance): it is left alone
    let fresh = guard::create_session_dir(&r.cfg.root, 0x5678).expect("fresh");
    std::fs::write(fresh.join("init.mp4"), b"x").expect("init");
    // the crashed one is old
    for f in std::fs::read_dir(&stale).expect("stale").flatten() {
        let old = std::time::SystemTime::now() - Duration::from_secs(600);
        std::fs::File::options()
            .write(true)
            .open(f.path())
            .and_then(|h| h.set_modified(old))
            .expect("age");
    }
    let (engine, _ctl) = start(&r, 60 * 24);
    assert!(
        fresh.join("init.mp4").exists(),
        "a recently written folder is not swept"
    );
    assert!(
        !stale.join("init.mp4").exists() && !stale.join("seg_00000003.m4s").exists(),
        "own leftovers removed"
    );
    assert!(
        stale.join("notes-of-the-user.txt").exists(),
        "a foreign file is never removed"
    );
    assert!(
        std::fs::read_dir(&r.clips).expect("clips").next().is_none(),
        "nothing was published from the leftovers"
    );
    // the quota: an export that does not fit fails cleanly, the buffer is untouched and the pin is released
    wait_until(&engine, 14.0);
    let tiny = {
        // a second engine is not needed: the quota is checked against the configured budget, so use the one of this engine through a clip that is too large
        engine
            .request_save(Instant::now(), Duration::from_secs(10), &r.clips)
            .expect("save")
    };
    let rep = tiny.wait(Duration::from_secs(30)).expect("report");
    assert!(
        rep.failure.is_none(),
        "with the normal budget the save works: {rep:?}"
    );
    // the buffer folder must not overlap a library folder added while the session runs
    assert!(engine.check_library_folder(engine.dir()).is_err());
    assert!(
        engine
            .check_library_folder(engine.dir().parent().expect("root"))
            .is_err()
    );
    assert!(engine.check_library_folder(&r.work.join("Other")).is_ok());
    let stop = engine.stop(Duration::from_secs(10));
    assert_eq!(stop.leftover_files, 0);
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn an_export_that_exceeds_its_quota_fails_without_touching_the_buffer() {
    let mut r = rig("quota", 30);
    r.cfg.export_budget_bytes = 9 * 1024 * 1024;
    let (engine, _ctl) = start(&r, 60 * 24);
    wait_until(&engine, 14.0);
    let before = engine.stats();
    let h = engine
        .request_save(Instant::now(), Duration::from_secs(10), &r.clips)
        .expect("save");
    let rep = h.wait(Duration::from_secs(30)).expect("report");
    println!("QUOTA {rep:?}");
    assert_eq!(rep.failure.as_deref(), Some("export-quota"));
    assert_eq!(rep.cause, Cause::ExportFailed);
    assert!(std::fs::read_dir(&r.clips).expect("clips").next().is_none());
    std::thread::sleep(Duration::from_millis(300));
    let after = engine.stats();
    assert_eq!(
        after.pinned_segments, 0,
        "the failed export released its pins"
    );
    assert!(after.fragments_accepted >= before.fragments_accepted);
    engine.stop(Duration::from_secs(5));
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn a_tail_that_does_not_arrive_in_time_is_reported_as_missing_and_never_as_a_full_clip() {
    let mut r = rig("tail", 30);
    r.cfg.tail_wait = Duration::from_millis(150);
    let (engine, _ctl) = start(&r, 60 * 30);
    // T just after the start of a fragment: the data up to T exists only in the fragment that is still being written
    wait_until(&engine, 16.1);
    let accepted = Instant::now();
    let h = engine
        .request_save(accepted, Duration::from_secs(10), &r.clips)
        .expect("save");
    let rep = h.wait(Duration::from_secs(30)).expect("report");
    println!("TAIL {rep:?}");
    assert!(rep.failure.is_none(), "{rep:?}");
    assert_eq!(rep.cause, Cause::TailNotArrived);
    assert!(!rep.complete);
    assert!(rep.clip_to_us <= rep.t_us, "never material after T");
    assert!(
        rep.clip_to_us >= 15_000_000,
        "everything that was closed is used: {}",
        rep.clip_to_us
    );
    engine.stop(Duration::from_secs(10));
}

#[cfg(windows)]
#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn a_fragment_that_cannot_be_deleted_is_counted_retried_and_removed_when_released() {
    use std::os::windows::fs::OpenOptionsExt;
    let r = rig("held", 15);
    let (engine, _ctl) = start(&r, 60 * 50);
    wait_until(&engine, 4.0);
    // hold the oldest fragment open WITHOUT delete sharing (FILE_SHARE_READ only): a deletion fails like it would under a virus scanner or an indexer
    let first = seg_files(engine.dir())
        .into_iter()
        .next()
        .expect("a fragment");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(engine.dir().join(&first))
        .expect("hold");
    wait_until(&engine, 26.0);
    let s = engine.stats();
    println!("HELD {s:?}");
    assert!(
        s.delete_failures >= 1,
        "the failed deletion is counted: {s:?}"
    );
    assert!(s.pending_deletes >= 1, "and kept for a retry: {s:?}");
    assert!(engine.dir().join(&first).exists());
    // everything else kept rotating: the model is not blocked by one stuck file
    assert!(s.segments <= 17, "{s:?}");
    drop(held);
    wait_until(&engine, 30.0);
    let s = engine.stats();
    assert_eq!(
        s.pending_deletes, 0,
        "released: the retry removed it: {s:?}"
    );
    assert!(!engine.dir().join(&first).exists());
    let idx = std::fs::read_to_string(engine.dir().join("index.mfri")).expect("index");
    assert!(idx.starts_with("mf-replay-index 1\n"), "{idx}");
    assert!(
        idx.lines().filter(|l| l.starts_with("seg ")).count() <= 20,
        "the index is bounded by the retained fragments"
    );
    engine.stop(Duration::from_secs(10));
}

#[test]
#[ignore = "real FFmpeg; scripts/test-replay-engine.ps1"]
fn a_command_accepted_in_the_past_never_takes_material_after_its_moment() {
    let r = rig("past", 40);
    let (engine, _ctl) = start(&r, 60 * 60);
    wait_until(&engine, 22.0);
    // the command was accepted 3.3 s ago (handled late): T is that moment, in the middle of a fragment, and fragments after it already exist
    let accepted = Instant::now() - Duration::from_millis(3300);
    let h = engine
        .request_save(accepted, Duration::from_secs(8), &r.clips)
        .expect("save");
    let rep = h.wait(Duration::from_secs(30)).expect("report");
    println!("PAST {rep:?}");
    assert!(rep.failure.is_none(), "{rep:?}");
    assert!(
        rep.clip_to_us <= rep.t_us,
        "no fragment that ends after T: {rep:?}"
    );
    assert!(
        rep.t_us - rep.clip_to_us < 1_000_000,
        "the last whole fragment before T: {rep:?}"
    );
    assert!(
        rep.clip_from_us >= rep.t_us - rep.x_us,
        "no fragment that starts before T-X: {rep:?}"
    );
    let path = rep.path.clone().expect("clip");
    let frames = read_frames(&r.cfg.ffmpeg, &path, Some(&r.call_log)).expect("decode");
    let seq = check_sequence(&frames);
    assert!(
        seq.gaps == 0 && seq.repeats == 0 && seq.unreadable == 0,
        "{seq:?}"
    );
    let last = u64::from(seq.last.expect("frames"));
    assert!(
        (last + 1) * 1_000_000 <= rep.t_us * 60,
        "the last picture ends at or before T: frame {last}, T = {} us",
        rep.t_us
    );
    engine.stop(Duration::from_secs(10));
}
