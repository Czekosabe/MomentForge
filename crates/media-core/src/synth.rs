//! Builders for minimal, structurally valid MP4 and Matroska files **without media samples** — test and benchmark support (hostile-input tests,
//! scanner corpora with thousands of files). The files are not playable; the real, playable test media are generated with FFmpeg by the
//! corpus script (`scripts/make-library-corpus.ps1`). Std only.

fn bx(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(payload.len() + 8);
    v.extend_from_slice(
        &u32::try_from(payload.len() + 8)
            .unwrap_or(u32::MAX)
            .to_be_bytes(),
    );
    v.extend_from_slice(typ);
    v.extend_from_slice(payload);
    v
}

/// One MP4 track description.
#[derive(Debug, Clone)]
pub struct Mp4Track {
    /// `track_ID` (0 = absent/invalid on purpose for ambiguity tests).
    pub id: u32,
    /// `true` = audio (`soun`), `false` = video (`vide`).
    pub audio: bool,
    /// Sample entry FourCC (`avc1`, `hvc1`, `mp4a`, …).
    pub codec: [u8; 4],
    /// Video width/height.
    pub size: (u16, u16),
    /// Audio channels / sample rate.
    pub audio_fmt: (u16, u32),
    /// Media timescale.
    pub timescale: u32,
    /// Track duration in media timescale units.
    pub duration: u32,
    /// `(sample count, sample delta)` rows of `stts`.
    pub stts: Vec<(u32, u32)>,
    /// Handler name (a title).
    pub name: Option<String>,
}

impl Mp4Track {
    /// A video track of `frames` frames at `fps` (CFR).
    #[must_use]
    pub fn video(id: u32, codec: &[u8; 4], w: u16, h: u16, fps: u32, frames: u32) -> Self {
        Self {
            id,
            audio: false,
            codec: *codec,
            size: (w, h),
            audio_fmt: (0, 0),
            timescale: fps * 100,
            duration: frames * 100,
            stts: vec![(frames, 100)],
            name: None,
        }
    }
    /// An audio track of `seconds` seconds.
    #[must_use]
    pub fn audio(id: u32, channels: u16, rate: u32, seconds: u32) -> Self {
        Self {
            id,
            audio: true,
            codec: *b"mp4a",
            size: (0, 0),
            audio_fmt: (channels, rate),
            timescale: rate,
            duration: rate * seconds,
            stts: Vec::new(),
            name: None,
        }
    }
}

fn trak(t: &Mp4Track) -> Vec<u8> {
    let mut tkhd = vec![0u8; 84];
    tkhd[12..16].copy_from_slice(&t.id.to_be_bytes());
    let mut mdhd = vec![0u8; 24];
    mdhd[12..16].copy_from_slice(&t.timescale.to_be_bytes());
    mdhd[16..20].copy_from_slice(&t.duration.to_be_bytes());
    mdhd[20..22].copy_from_slice(&0x55C4u16.to_be_bytes()); // "und"
    let mut hdlr = vec![0u8; 24];
    hdlr[8..12].copy_from_slice(if t.audio { b"soun" } else { b"vide" });
    hdlr.extend_from_slice(t.name.as_deref().unwrap_or("VideoHandler").as_bytes());
    hdlr.push(0);
    let mut entry = vec![0u8; 86];
    entry[0..4].copy_from_slice(&86u32.to_be_bytes());
    entry[4..8].copy_from_slice(&t.codec);
    if t.audio {
        entry[24..26].copy_from_slice(&t.audio_fmt.0.to_be_bytes());
        entry[32..36].copy_from_slice(&(t.audio_fmt.1 << 16).to_be_bytes());
    } else {
        entry[32..34].copy_from_slice(&t.size.0.to_be_bytes());
        entry[34..36].copy_from_slice(&t.size.1.to_be_bytes());
    }
    let mut stsd = vec![0u8; 8];
    stsd[4..8].copy_from_slice(&1u32.to_be_bytes());
    stsd.extend_from_slice(&entry);
    let mut stts = vec![0u8; 8];
    stts[4..8].copy_from_slice(&u32::try_from(t.stts.len()).unwrap_or(0).to_be_bytes());
    for (c, d) in &t.stts {
        stts.extend_from_slice(&c.to_be_bytes());
        stts.extend_from_slice(&d.to_be_bytes());
    }
    let mut stbl = bx(b"stsd", &stsd);
    if !t.audio {
        stbl.extend_from_slice(&bx(b"stts", &stts));
        let mut stsz = vec![0u8; 12];
        let n: u32 = t.stts.iter().fold(0u32, |a, (c, _)| a.saturating_add(*c));
        stsz[8..12].copy_from_slice(&n.to_be_bytes());
        stbl.extend_from_slice(&bx(b"stsz", &stsz));
    }
    let minf = bx(b"minf", &bx(b"stbl", &stbl));
    let mut mdia = bx(b"mdhd", &mdhd);
    mdia.extend_from_slice(&bx(b"hdlr", &hdlr));
    mdia.extend_from_slice(&minf);
    let mut trak = bx(b"tkhd", &tkhd);
    trak.extend_from_slice(&bx(b"mdia", &mdia));
    bx(b"trak", &trak)
}

/// Builds `ftyp` + `moov` (+ an `mdat` of `mdat_len` zero bytes after the `moov`, so that large files can be simulated cheaply).
///
/// `creation_mac_s` is the `mvhd` creation time in seconds since 1904 (0 = not stated). `movie_duration` is in the movie timescale
/// (1000 ticks per second).
#[must_use]
pub fn mp4(
    tracks: &[Mp4Track],
    movie_duration_ms: u32,
    creation_mac_s: u32,
    mdat_len: usize,
) -> Vec<u8> {
    let mut mvhd = vec![0u8; 100];
    mvhd[4..8].copy_from_slice(&creation_mac_s.to_be_bytes());
    mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&movie_duration_ms.to_be_bytes());
    let mut moov = bx(b"mvhd", &mvhd);
    for t in tracks {
        moov.extend_from_slice(&trak(t));
    }
    let mut out = bx(b"ftyp", b"isom\0\0\x02\0isomiso2avc1mp41");
    out.extend_from_slice(&bx(b"moov", &moov));
    if mdat_len > 0 {
        out.extend_from_slice(&bx(b"mdat", &vec![0u8; mdat_len]));
    }
    out
}

// ---- Matroska ------------------------------------------------------------------------------------------------------------------------------

fn el(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    v.push(0x01); // 8-byte size vint
    v.extend_from_slice(&(payload.len() as u64).to_be_bytes()[1..]);
    v.extend_from_slice(payload);
    v
}
fn uel(id: &[u8], v: u64) -> Vec<u8> {
    el(id, &v.to_be_bytes())
}

/// One Matroska track description.
#[derive(Debug, Clone)]
pub struct MkvTrack {
    /// `TrackNumber`.
    pub number: u64,
    /// `TrackUID` (0 = omit).
    pub uid: u64,
    /// `true` = audio.
    pub audio: bool,
    /// `CodecID`.
    pub codec: String,
    /// Video size.
    pub size: (u32, u32),
    /// Audio channels / rate.
    pub audio_fmt: (u32, u32),
    /// `DefaultDuration` in ns (0 = omit).
    pub default_duration_ns: u64,
}

impl MkvTrack {
    /// A video track.
    #[must_use]
    pub fn video(number: u64, uid: u64, codec: &str, w: u32, h: u32, fps: u32) -> Self {
        Self {
            number,
            uid,
            audio: false,
            codec: codec.into(),
            size: (w, h),
            audio_fmt: (0, 0),
            default_duration_ns: 1_000_000_000 / u64::from(fps.max(1)),
        }
    }
    /// An audio track.
    #[must_use]
    pub fn audio(number: u64, uid: u64, codec: &str, channels: u32, rate: u32) -> Self {
        Self {
            number,
            uid,
            audio: true,
            codec: codec.into(),
            size: (0, 0),
            audio_fmt: (channels, rate),
            default_duration_ns: 0,
        }
    }
}

/// Builds a Matroska/WebM file: EBML header (`doctype`), Info (scale 1 ms, `duration_ms`, optional `DateUTC` in ns since 2001), Tracks and one
/// Cluster with `blocks` SimpleBlocks for track `video_number` at `frame_ms` spacing (each block carries 1 payload byte).
#[must_use]
pub fn mkv(
    doctype: &str,
    tracks: &[MkvTrack],
    duration_ms: Option<f64>,
    date_utc_ns: Option<i64>,
    video_number: u64,
    blocks: u32,
    frame_ms: u16,
) -> Vec<u8> {
    let mut out = el(
        &[0x1A, 0x45, 0xDF, 0xA3],
        &el(&[0x42, 0x82], doctype.as_bytes()),
    );
    let mut info = uel(&[0x2A, 0xD7, 0xB1], 1_000_000);
    if let Some(d) = duration_ms {
        info.extend_from_slice(&el(&[0x44, 0x89], &d.to_be_bytes()));
    }
    if let Some(ns) = date_utc_ns {
        info.extend_from_slice(&el(&[0x44, 0x61], &ns.to_be_bytes()));
    }
    let mut tr = Vec::new();
    for t in tracks {
        let mut e = uel(&[0xD7], t.number);
        if t.uid != 0 {
            e.extend_from_slice(&uel(&[0x73, 0xC5], t.uid));
        }
        e.extend_from_slice(&uel(&[0x83], if t.audio { 2 } else { 1 }));
        e.extend_from_slice(&el(&[0x86], t.codec.as_bytes()));
        if t.default_duration_ns > 0 {
            e.extend_from_slice(&uel(&[0x23, 0xE3, 0x83], t.default_duration_ns));
        }
        if t.audio {
            let mut a = el(&[0xB5], &f64::from(t.audio_fmt.1).to_be_bytes());
            a.extend_from_slice(&uel(&[0x9F], u64::from(t.audio_fmt.0)));
            e.extend_from_slice(&el(&[0xE1], &a));
        } else {
            let mut v = uel(&[0xB0], u64::from(t.size.0));
            v.extend_from_slice(&uel(&[0xBA], u64::from(t.size.1)));
            e.extend_from_slice(&el(&[0xE0], &v));
        }
        tr.extend_from_slice(&el(&[0xAE], &e));
    }
    let mut cluster = uel(&[0xE7], 0);
    for k in 0..blocks {
        let mut b = vec![0x80 | u8::try_from(video_number).unwrap_or(1)];
        let tc = u16::try_from(u32::from(frame_ms) * k).unwrap_or(u16::MAX);
        b.extend_from_slice(&tc.to_be_bytes());
        b.push(0x80);
        b.push(0);
        cluster.extend_from_slice(&el(&[0xA3], &b));
    }
    let mut seg = el(&[0x15, 0x49, 0xA9, 0x66], &info);
    seg.extend_from_slice(&el(&[0x16, 0x54, 0xAE, 0x6B], &tr));
    seg.extend_from_slice(&el(&[0x1F, 0x43, 0xB6, 0x75], &cluster));
    out.extend_from_slice(&el(&[0x18, 0x53, 0x80, 0x67], &seg));
    out
}
