//! Hostile and malformed input: the probe must return a classified error (never panic, hang or allocate without bound).
//! Built in debug mode, where integer overflow panics — so an overflow in the parser fails these tests.

use media_core::budget::Budget;
use media_core::container::{ContainerLimits, read_container};
use media_core::model::{ContainerKind, FrameTiming, MetaState, TrackIdentity};
use media_core::probe::{ProbeError, describe};
use media_core::synth::{MkvTrack, Mp4Track, mkv, mp4};
use std::io::Cursor;
use std::time::Duration;

fn read(data: &[u8]) -> Result<media_core::container::ContainerInfo, ProbeError> {
    read_with(data, &ContainerLimits::default())
}
fn read_with(
    data: &[u8],
    lim: &ContainerLimits,
) -> Result<media_core::container::ContainerInfo, ProbeError> {
    let bud = Budget::new(Duration::from_secs(5), None);
    read_container(Cursor::new(data.to_vec()), data.len() as u64, lim, &bud)
}

fn good_mp4() -> Vec<u8> {
    mp4(
        &[
            Mp4Track::video(1, b"avc1", 1920, 1080, 60, 600),
            Mp4Track::audio(2, 2, 48_000, 10),
        ],
        10_000,
        3_800_000_000, // 2024-ish in seconds since 1904
        0,
    )
}

fn good_mkv() -> Vec<u8> {
    mkv(
        "webm",
        &[
            MkvTrack::video(1, 111, "V_VP9", 1280, 720, 30),
            MkvTrack::audio(2, 222, "A_OPUS", 2, 48_000),
        ],
        Some(3000.0),
        Some(800_000_000_000_000_000),
        1,
        100,
        33,
    )
}

#[test]
fn valid_mp4_is_described() {
    let m = describe(&read(&good_mp4()).unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(m.container, ContainerKind::Mp4);
    assert_eq!(m.duration_ms, Some(10_000));
    let v = m.video.as_ref().expect("video");
    assert_eq!(
        (v.codec.as_str(), v.width, v.height),
        ("h264", Some(1920), Some(1080))
    );
    assert_eq!(v.fps_nominal_milli, Some(60_000));
    assert_eq!(v.timing, FrameTiming::Cfr);
    assert_eq!(m.audio.len(), 1);
    assert_eq!(m.audio[0].codec, "aac");
    assert_eq!(m.audio[0].channels, Some(2));
    assert_eq!(m.audio[0].identity, TrackIdentity::ContainerId);
    assert_eq!(m.state(), MetaState::Complete);
    assert!(
        m.recorded_ms.is_some(),
        "mvhd creation time must become the recording date"
    );
}

#[test]
fn creation_time_zero_is_not_a_date() {
    let d = mp4(&[Mp4Track::video(1, b"avc1", 640, 360, 30, 30)], 1000, 0, 0);
    assert_eq!(
        describe(&read(&d).unwrap_or_else(|e| panic!("{e}"))).recorded_ms,
        None
    );
}

#[test]
fn valid_webm_is_described() {
    let m = describe(&read(&good_mkv()).unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(m.container, ContainerKind::WebM);
    assert_eq!(m.duration_ms, Some(3000));
    let v = m.video.as_ref().expect("video");
    assert_eq!(
        (v.codec.as_str(), v.width, v.height),
        ("vp9", Some(1280), Some(720))
    );
    assert_eq!(v.fps_nominal_milli, Some(30_000));
    assert_eq!(m.audio[0].codec, "opus");
    assert_eq!(m.audio[0].identity, TrackIdentity::ContainerUid);
    assert!(m.recorded_ms.is_some());
}

#[test]
fn largesize_near_u64_max_is_damage_not_overflow() {
    let mut d = bx_ftyp();
    // box with size field 1 (= 64-bit largesize) and largesize = u64::MAX
    d.extend_from_slice(&1u32.to_be_bytes());
    d.extend_from_slice(b"free");
    d.extend_from_slice(&u64::MAX.to_be_bytes());
    d.extend_from_slice(&[0u8; 64]);
    assert!(
        matches!(read(&d), Err(ProbeError::Damaged(_))),
        "{:?}",
        read(&d).err()
    );
}

#[test]
fn box_smaller_than_header_is_damage() {
    let mut d = bx_ftyp();
    d.extend_from_slice(&4u32.to_be_bytes());
    d.extend_from_slice(b"free");
    d.extend_from_slice(&[0u8; 32]);
    assert!(matches!(read(&d), Err(ProbeError::Damaged(_))));
}

fn bx_ftyp() -> Vec<u8> {
    let mut d = Vec::new();
    d.extend_from_slice(&32u32.to_be_bytes());
    d.extend_from_slice(b"ftypisom\0\0\x02\0isomiso2avc1mp41");
    d
}

#[test]
fn moov_over_the_limit_is_refused_before_allocation() {
    let d = good_mp4();
    let lim = ContainerLimits {
        max_moov_bytes: 100,
        ..ContainerLimits::default()
    };
    assert!(matches!(
        read_with(&d, &lim),
        Err(ProbeError::LimitExceeded(_))
    ));
    // a header that CLAIMS a 3 GiB moov inside a tiny file is damage (cut off), never a 3 GiB allocation
    let mut e = bx_ftyp();
    e.extend_from_slice(&0xC000_0000u32.to_be_bytes());
    e.extend_from_slice(b"moov");
    e.extend_from_slice(&[0u8; 16]);
    assert!(matches!(read(&e), Err(ProbeError::Damaged(_))));
}

#[test]
fn hostile_stts_does_not_overflow() {
    let mut t = Mp4Track::video(1, b"avc1", 640, 360, 30, 1);
    t.stts = vec![(u32::MAX, u32::MAX); 5000];
    let d = mp4(&[t], 1000, 0, 0);
    let info = read(&d).unwrap_or_else(|e| panic!("{e}"));
    let _ = describe(&info);
}

#[test]
fn many_distinct_frame_durations_are_bounded_and_variable() {
    let mut t = Mp4Track::video(1, b"avc1", 640, 360, 30, 1);
    t.stts = (1..=2000u32).map(|i| (1, i)).collect();
    let d = mp4(&[t], 1000, 0, 0);
    let m = describe(&read(&d).unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(m.video.as_ref().expect("video").timing, FrameTiming::Vfr);
}

#[test]
fn track_count_is_bounded() {
    let tracks: Vec<Mp4Track> = (1..=200)
        .map(|i| Mp4Track::audio(i, 2, 48_000, 1))
        .collect();
    let d = mp4(&tracks, 1000, 0, 0);
    let info = read(&d).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(info.tracks.len(), ContainerLimits::default().max_tracks);
    assert!(info.tracks_truncated);
    assert!(describe(&info).tracks_truncated);
}

#[test]
fn duplicate_or_zero_audio_ids_are_ambiguous() {
    let d = mp4(
        &[
            Mp4Track::video(1, b"avc1", 640, 360, 30, 30),
            Mp4Track::audio(2, 2, 48_000, 1),
            Mp4Track::audio(2, 2, 48_000, 1),
        ],
        1000,
        0,
        0,
    );
    let m = describe(&read(&d).unwrap_or_else(|e| panic!("{e}")));
    assert!(m.audio_mapping_ambiguous());
    let z = mp4(
        &[
            Mp4Track::video(1, b"avc1", 640, 360, 30, 30),
            Mp4Track::audio(0, 2, 48_000, 1),
        ],
        1000,
        0,
        0,
    );
    assert!(describe(&read(&z).unwrap_or_else(|e| panic!("{e}"))).audio_mapping_ambiguous());
    // Matroska with identical UIDs falls back to the track numbers when those are unique
    let k = mkv(
        "matroska",
        &[
            MkvTrack::video(1, 7, "V_MPEG4/ISO/AVC", 640, 360, 30),
            MkvTrack::audio(2, 9, "A_AAC", 2, 48_000),
            MkvTrack::audio(3, 9, "A_AAC", 2, 48_000),
        ],
        Some(1000.0),
        None,
        1,
        10,
        33,
    );
    let mm = describe(&read(&k).unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(mm.audio[0].identity, TrackIdentity::ContainerId);
}

#[test]
fn fragmented_or_unstated_duration_stays_unknown() {
    let d = mp4(&[Mp4Track::video(1, b"avc1", 640, 360, 30, 30)], 0, 0, 0);
    let m = describe(&read(&d).unwrap_or_else(|e| panic!("{e}")));
    // movie duration 0 is "not stated"; the track duration (30 frames) is a real value of the file
    assert_eq!(m.duration_ms, Some(1000));
    let mut t = Mp4Track::video(1, b"avc1", 640, 360, 30, 30);
    t.duration = 0;
    let m2 = describe(&read(&mp4(&[t], 0, 0, 0)).unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(m2.duration_ms, None);
    assert_eq!(m2.state(), MetaState::Partial);
}

#[test]
fn matroska_hostile_scale_and_timestamps_are_damage() {
    // time stamp scale of 2^60 ns
    let mut d = good_mkv();
    let needle = [0x2A, 0xD7, 0xB1, 0x01, 0, 0, 0, 0, 0, 0, 8];
    let at = d
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("scale element");
    let v = (1u64 << 60).to_be_bytes();
    d[at + 11..at + 11 + 8].copy_from_slice(&v);
    assert!(
        matches!(read(&d), Err(ProbeError::Damaged(_))),
        "{:?}",
        read(&d).err()
    );
}

#[test]
fn matroska_scan_is_bounded_and_drops_misleading_statistics() {
    let d = mkv(
        "matroska",
        &[MkvTrack::video(1, 5, "V_MPEG4/ISO/AVC", 640, 360, 30)],
        None,
        None,
        1,
        500,
        33,
    );
    let lim = ContainerLimits {
        max_mkv_blocks: 100,
        ..ContainerLimits::default()
    };
    let info = read_with(&d, &lim).unwrap_or_else(|e| panic!("{e}"));
    assert!(info.scan_truncated);
    assert_eq!(info.duration_s, None, "no duration from a partial scan");
    assert_eq!(info.tracks[0].sample_count, None);
    // the whole file scanned: the duration is derived from block times and says so
    let full = read(&d).unwrap_or_else(|e| panic!("{e}"));
    assert!(!full.scan_truncated);
    assert!(full.duration_s.is_some());
    assert!(describe(&full).notes.iter().any(|n| n.contains("derived")));
}

#[test]
fn garbage_and_short_files_are_classified() {
    assert!(matches!(read(&[]), Err(ProbeError::Damaged(_))));
    assert!(matches!(read(&[0u8; 8]), Err(ProbeError::Damaged(_))));
    assert!(matches!(
        read(&[0xAB; 4096]),
        Err(ProbeError::NotSupported(_))
    ));
    assert!(matches!(
        read(b"RIFF\x00\x00\x00\x00AVI LIST........"),
        Err(ProbeError::NotSupported(_))
    ));
    assert!(
        matches!(read(&bx_ftyp()), Err(ProbeError::Damaged(_))),
        "ftyp only: no moov"
    );
}

#[test]
fn cancellation_and_deadline_are_honoured() {
    let d = good_mp4();
    let tok = media_core::budget::CancelToken::new();
    tok.cancel();
    let bud = Budget::new(Duration::from_secs(5), Some(tok));
    assert_eq!(
        read_container(
            Cursor::new(d.clone()),
            d.len() as u64,
            &ContainerLimits::default(),
            &bud
        )
        .err(),
        Some(ProbeError::Cancelled)
    );
    // an already expired deadline stops a walk that has many boxes (the clock is read every 32nd check)
    let mut many = bx_ftyp();
    for _ in 0..3000 {
        many.extend_from_slice(&8u32.to_be_bytes());
        many.extend_from_slice(b"free");
    }
    let bud = Budget::new(Duration::ZERO, None);
    let r = read_container(
        Cursor::new(many.clone()),
        many.len() as u64,
        &ContainerLimits::default(),
        &bud,
    );
    assert!(
        matches!(r, Err(ProbeError::TimedOut | ProbeError::LimitExceeded(_))),
        "{r:?}"
    );
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn survive(data: &[u8]) {
    let bud = Budget::new(Duration::from_secs(2), None);
    let t0 = std::time::Instant::now();
    let _ = read_container(
        Cursor::new(data.to_vec()),
        data.len() as u64,
        &ContainerLimits::default(),
        &bud,
    )
    .map(|i| describe(&i));
    assert!(
        t0.elapsed() < Duration::from_secs(3),
        "a mutated file took {:?}",
        t0.elapsed()
    );
}

#[test]
fn every_truncation_and_many_bit_flips_survive() {
    for original in [good_mp4(), good_mkv()] {
        for cut in 0..original.len() {
            survive(&original[..cut]);
        }
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for _ in 0..4000 {
            let mut m = original.clone();
            for _ in 0..=(rng.next() % 4) {
                let at = (rng.next() as usize) % m.len();
                m[at] = match rng.next() % 3 {
                    0 => 0xFF,
                    1 => 0x00,
                    _ => rng.next() as u8,
                };
            }
            survive(&m);
        }
    }
}
