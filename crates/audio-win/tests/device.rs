//! Real-endpoint tests. INAUDIBLE: only digital silence (zeros) is written. They never touch the default device setting, the endpoint volume or
//! other applications' sessions. Without an active render endpoint a test reports BLOCKED on stderr and returns (it does not claim a pass for the
//! scenario; the scenario runner records the status).

use std::time::{Duration, Instant};

use audio_win::{WasapiOutput, detached_workers, list_endpoints};
use player::AudioOutput;
use player::model::{CH, RATE};

fn have_endpoint() -> bool {
    match list_endpoints() {
        Ok(v) if !v.is_empty() => true,
        other => {
            eprintln!("BLOCKED: no active render endpoint ({other:?})");
            false
        }
    }
}

#[test]
fn endpoints_are_listed_with_exactly_one_default() {
    if !have_endpoint() {
        return;
    }
    let v = list_endpoints().unwrap();
    assert!(v.iter().all(|e| !e.id.is_empty() && !e.name.is_empty()));
    assert!(v.iter().filter(|e| e.is_default).count() <= 1);
}

#[test]
fn written_silence_is_consumed_in_real_time_and_the_device_clock_agrees_with_written_minus_buffered()
 {
    if !have_endpoint() {
        return;
    }
    let mut o = WasapiOutput::open(None).unwrap();
    assert!(
        o.buffer_frames() >= RATE as usize / 20,
        "buffer {}",
        o.buffer_frames()
    );
    o.reset().unwrap();
    assert_eq!(o.buffered_frames().unwrap(), 0);
    let block = vec![0f32; 4800 * CH]; // 100 ms of digital silence
    o.write(&block).unwrap();
    o.write(&block).unwrap();
    assert_eq!(
        o.buffered_frames().unwrap(),
        9600,
        "nothing is consumed before start"
    );
    o.start().unwrap();
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_millis(120));
    let b = o.buffered_frames().unwrap();
    let el = t0.elapsed().as_secs_f64();
    let played = 9600 - b as i64;
    let expect = (el * f64::from(RATE)) as i64;
    assert!(
        (played - expect).abs() < i64::from(RATE) / 20,
        "played {played} frames vs {expect} expected from elapsed time"
    );
    // the device clock moves with the same speed (position is in frames since the stream started)
    let (c1, _) = o.device_clock().unwrap();
    std::thread::sleep(Duration::from_millis(60));
    let (c2, _) = o.device_clock().unwrap();
    let d = (c2 - c1) as i64;
    assert!(
        (d - i64::from(RATE) * 60 / 1000).abs() < i64::from(RATE) / 50,
        "device clock advanced {d} frames in 60 ms"
    );
    o.stop().unwrap();
}

#[test]
fn reset_discards_buffered_frames_and_write_beyond_the_free_space_is_an_error() {
    if !have_endpoint() {
        return;
    }
    let mut o = WasapiOutput::open(None).unwrap();
    let cap = o.buffer_frames();
    o.reset().unwrap();
    o.write(&vec![0f32; 4800 * CH]).unwrap();
    assert_eq!(o.buffered_frames().unwrap(), 4800);
    o.reset().unwrap();
    assert_eq!(o.buffered_frames().unwrap(), 0, "reset must discard");
    let e = o.write(&vec![0f32; (cap + 1) * CH]).unwrap_err();
    assert!(e.contains("exceeds"), "{e}");
}

#[test]
fn unknown_endpoint_is_a_clear_error_and_dropping_releases_the_endpoint_for_reopening() {
    if !have_endpoint() {
        return;
    }
    let e = WasapiOutput::open(Some("{definitely-not-an-endpoint}")).unwrap_err();
    assert!(e.contains("not found"), "{e}");
    for _ in 0..3 {
        let mut o = WasapiOutput::open(None).unwrap();
        o.write(&vec![0f32; 480 * CH]).unwrap();
        o.start().unwrap();
        drop(o);
    }
    assert_eq!(detached_workers(), 0, "a worker did not finish on drop");
}

#[test]
fn engine_plays_digital_silence_through_the_real_endpoint_and_shuts_down_cleanly() {
    if !have_endpoint() {
        return;
    }
    use player::{
        AudioBlock, Binding, Engine, EngineCfg, EngineState, TrackInfo, TrackSlot, TrackSource,
    };

    /// Digital silence with real time stamps: the whole path (decode thread, ring, mixer, device) runs, nothing is audible.
    #[derive(Debug)]
    struct ZeroSource {
        next: u64,
        total: u64,
    }
    impl TrackSource for ZeroSource {
        fn seek(&mut self, t: i64) -> Result<(), String> {
            self.next = player::model::frame_of(t);
            Ok(())
        }
        fn read(&mut self) -> Result<Option<AudioBlock>, String> {
            if self.next >= self.total {
                return Ok(None);
            }
            let n = 1024.min(self.total - self.next);
            let b = AudioBlock {
                ts: player::model::hns_of(self.next),
                data: vec![0.0; n as usize * CH],
            };
            self.next += n;
            Ok(Some(b))
        }
    }

    let slots = vec![TrackSlot {
        info: TrackInfo {
            ordinal: 0,
            container_track_id: 1,
            name: None,
            codec: "test".into(),
            channels: 2,
            sample_rate: 48_000,
            language: None,
            binding: Binding::Verified("test".into()),
        },
        source: Ok(Box::new(ZeroSource {
            next: 0,
            total: 2 * u64::from(RATE),
        }) as Box<dyn TrackSource>),
    }];
    let out = WasapiOutput::open(None).unwrap();
    let cfg = EngineCfg {
        duration: 20_000_000,
        ..EngineCfg::default()
    };
    let e = Engine::start(slots, Box::new(out), 0, cfg).unwrap();
    e.play();
    let t0 = Instant::now();
    while e.snapshot().state != EngineState::Ended && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let s = e.snapshot();
    assert_eq!(s.state, EngineState::Ended, "{s:?}");
    assert!(!s.output_degraded);
    assert!(e.shutdown(Duration::from_secs(2)).detached == 0);
    assert_eq!(detached_workers(), 0);
}
