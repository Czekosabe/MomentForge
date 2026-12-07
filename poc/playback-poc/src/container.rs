//! Minimal, read-only container reader for MP4 (ISO BMFF) and Matroska/WebM (Task 008, L-39). EXPERIMENTAL; safe code only.
//!
//! Purpose: a track identity and timing description that does NOT depend on the order in which a playback backend enumerates streams.
//! Media Foundation's MP4 source exposes no track id, name or language (measured), lists the streams in the REVERSE of the file order and the
//! MKV source reports a wrong nominal frame rate for files without `DefaultDuration`. This module reads the container metadata itself:
//! per track the container's own id, order, kind, codec, language, name, audio/video parameters, edit-list start offsets and frame timing
//! (nominal vs average rate, constant vs variable). It never modifies the file and never trusts a size field beyond fixed limits.
//!
//! Not a general demuxer: no sample data is read; fragmented MP4 (`moof`) and encrypted files are reported as unsupported timing (`Timing::Unknown`).

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// Largest `moov` box read into memory (a 10-hour recording has a few MiB; anything larger is rejected, not allocated).
const MAX_MOOV_BYTES: u64 = 256 * 1024 * 1024;
/// Largest number of block time stamps stored per Matroska track (memory bound; the rest is only counted).
const MAX_STORED_TIMESTAMPS: usize = 1 << 21;

/// Container family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// ISO base media file (MP4, MOV, M4A).
    Mp4,
    /// Matroska / WebM.
    Mkv,
}

/// Kind of a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    /// Video.
    Video,
    /// Audio.
    Audio,
    /// Subtitles, data, anything else.
    Other,
}

/// Frame timing class of a video track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timing {
    /// All frame durations equal (within the container's time stamp resolution).
    Cfr,
    /// Frame durations vary.
    Vfr,
    /// Could not be determined.
    Unknown,
    /// Not a video track.
    NotVideo,
}

/// One track as written in the container.
#[derive(Debug, Clone)]
pub struct TrackMeta {
    /// Position among all tracks in file order (0-based).
    pub index: usize,
    /// Container track id (MP4 `track_ID`, Matroska `TrackNumber`).
    pub id: u64,
    /// Matroska `TrackUID` (stable identity inside the file), if any.
    pub uid: Option<u64>,
    /// Kind.
    pub kind: TrackKind,
    /// MP4 sample entry FourCC or Matroska `CodecID`.
    pub codec: String,
    /// Language as written (ISO 639-2 for MP4, Matroska language), if any.
    pub language: Option<String>,
    /// Track name (MP4 handler name, Matroska `Name`), if any.
    pub name: Option<String>,
    /// Video size.
    pub size: Option<(u32, u32)>,
    /// Audio sample rate (Hz).
    pub sample_rate: Option<u32>,
    /// Audio channels.
    pub channels: Option<u32>,
    /// Number of samples (MP4) / blocks (Matroska).
    pub sample_count: Option<u64>,
    /// Track duration in seconds.
    pub duration_s: Option<f64>,
    /// Time before the first presented sample on the movie time line: MP4 leading EMPTY edit; Matroska time of the first block. Seconds.
    pub start_offset_s: Option<f64>,
    /// MP4 only: media time at which the first non-empty edit starts (e.g. AAC priming that players skip). Seconds.
    pub first_edit_media_time_s: Option<f64>,
    /// Nominal frame rate as the container declares it (MP4: most frequent sample duration; Matroska: `DefaultDuration`).
    pub nominal_fps: Option<f64>,
    /// Average frame rate from the real time stamps.
    pub average_fps: Option<f64>,
    /// Constant or variable frame rate.
    pub timing: Timing,
    /// MP4 video only: `Some(true)` when the track has NO composition-offset table (`ctts`), i.e. decode order = presentation order, so no picture can
    /// be decoded after a key frame and shown before it (no leading pictures; Task 020, seek preroll). `None` = not known (Matroska, other tracks).
    pub no_reordering: Option<bool>,
}

/// All tracks of a file.
#[derive(Debug, Clone)]
pub struct ContainerInfo {
    /// Family.
    pub container: Container,
    /// Tracks in file order.
    pub tracks: Vec<TrackMeta>,
    /// Movie duration in seconds, if known.
    pub duration_s: Option<f64>,
}

/// True when a sample table (`stbl` payload) PROVES that decode order is presentation order (no leading pictures): it lists samples (`stsz` with a non-zero
/// count) and has no composition-offset box. A fragmented file has an empty sample table in its `moov` (offsets live in `trun`), so it proves nothing.
fn no_reordering_of(stbl: &[u8]) -> bool {
    let has_samples = find(stbl, b"stsz").is_some_and(|z| z.len() >= 12 && be32(&z[8..]) > 0);
    has_samples && find(stbl, b"ctts").is_none()
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}
fn be64(b: &[u8]) -> u64 {
    u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}
fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

/// Iterates the boxes of `buf`: `(type, payload)`; a malformed size ends the iteration instead of panicking.
fn boxes(buf: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut p = 0usize;
    while p + 8 <= buf.len() {
        let mut size = u64::from(be32(&buf[p..]));
        let typ = [buf[p + 4], buf[p + 5], buf[p + 6], buf[p + 7]];
        let mut head = 8usize;
        if size == 1 {
            if p + 16 > buf.len() {
                break;
            }
            size = be64(&buf[p + 8..]);
            head = 16;
        } else if size == 0 {
            size = (buf.len() - p) as u64;
        }
        if size < head as u64 || p as u64 + size > buf.len() as u64 {
            break;
        }
        out.push((typ, &buf[p + head..p + size as usize]));
        p += size as usize;
    }
    out
}

fn find<'a>(buf: &'a [u8], typ: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(buf)
        .into_iter()
        .find(|(t, _)| t == typ)
        .map(|(_, b)| b)
}

fn language_code(packed: u16) -> Option<String> {
    if packed == 0 || packed == 0x7FFF {
        return None;
    }
    let c = |v: u16| char::from(((v & 0x1F) as u8) + 0x60);
    Some(
        [c(packed >> 10), c(packed >> 5), c(packed)]
            .iter()
            .collect(),
    )
}

fn timing_from_deltas(
    entries: &[(u32, u32)],
    timescale: u32,
) -> (Timing, Option<f64>, Option<f64>) {
    let total: u64 = entries.iter().map(|(c, _)| u64::from(*c)).sum();
    let ticks: u64 = entries
        .iter()
        .map(|(c, d)| u64::from(*c) * u64::from(*d))
        .sum();
    if total == 0 || ticks == 0 || timescale == 0 {
        return (Timing::Unknown, None, None);
    }
    let mode = entries
        .iter()
        .max_by_key(|(c, _)| *c)
        .map_or(0, |(_, d)| *d);
    let nominal = (mode > 0).then(|| f64::from(timescale) / f64::from(mode));
    let average = Some(total as f64 * f64::from(timescale) / ticks as f64);
    // a single odd last duration is common (muxers round the last sample); anything else that differs makes the stream variable
    let minority: u64 = entries
        .iter()
        .filter(|(_, d)| *d != mode)
        .map(|(c, _)| u64::from(*c))
        .sum();
    let timing = if minority == 0 || (minority <= 1 && total > 2) {
        Timing::Cfr
    } else {
        Timing::Vfr
    };
    (timing, nominal, average)
}

/// Parses the `moov` box of an MP4 file.
fn parse_moov(moov: &[u8]) -> ContainerInfo {
    let mut movie_ts = 0u32;
    let mut movie_dur = None;
    if let Some(mvhd) = find(moov, b"mvhd")
        && mvhd.len() >= 20
    {
        let v1 = mvhd[0] == 1;
        if v1 && mvhd.len() >= 32 {
            movie_ts = be32(&mvhd[20..]);
            movie_dur = Some(be64(&mvhd[24..]));
        } else if !v1 {
            movie_ts = be32(&mvhd[12..]);
            movie_dur = Some(u64::from(be32(&mvhd[16..])));
        }
    }
    let mut tracks = Vec::new();
    for (typ, trak) in boxes(moov) {
        if &typ != b"trak" {
            continue;
        }
        let mut t = TrackMeta {
            index: tracks.len(),
            id: 0,
            uid: None,
            kind: TrackKind::Other,
            codec: String::new(),
            language: None,
            name: None,
            size: None,
            sample_rate: None,
            channels: None,
            sample_count: None,
            duration_s: None,
            start_offset_s: None,
            first_edit_media_time_s: None,
            nominal_fps: None,
            average_fps: None,
            timing: Timing::NotVideo,
            no_reordering: None,
        };
        if let Some(tkhd) = find(trak, b"tkhd")
            && tkhd.len() >= 24
        {
            t.id = if tkhd[0] == 1 {
                u64::from(be32(&tkhd[20..]))
            } else {
                u64::from(be32(&tkhd[12..]))
            };
        }
        let mut media_ts = 0u32;
        if let Some(mdia) = find(trak, b"mdia") {
            if let Some(mdhd) = find(mdia, b"mdhd")
                && mdhd.len() >= 24
            {
                let v1 = mdhd[0] == 1;
                let (ts, dur, lang) = if v1 && mdhd.len() >= 36 {
                    (be32(&mdhd[20..]), be64(&mdhd[24..]), be16(&mdhd[32..]))
                } else {
                    (
                        be32(&mdhd[12..]),
                        u64::from(be32(&mdhd[16..])),
                        be16(&mdhd[20..]),
                    )
                };
                media_ts = ts;
                if ts > 0 {
                    t.duration_s = Some(dur as f64 / f64::from(ts));
                }
                t.language = language_code(lang);
            }
            if let Some(hdlr) = find(mdia, b"hdlr")
                && hdlr.len() >= 12
            {
                t.kind = match &hdlr[8..12] {
                    b"vide" => TrackKind::Video,
                    b"soun" => TrackKind::Audio,
                    _ => TrackKind::Other,
                };
                if hdlr.len() > 24 {
                    let name = String::from_utf8_lossy(&hdlr[24..])
                        .trim_matches(['\0', ' '])
                        .to_string();
                    // ffmpeg writes "SoundHandler" / "VideoHandler" for tracks without a title: generic, not an identity
                    if !name.is_empty() && !name.ends_with("Handler") {
                        t.name = Some(name);
                    }
                }
            }
            if let Some(stbl) = find(mdia, b"minf").and_then(|m| find(m, b"stbl")) {
                if let Some(stsd) = find(stbl, b"stsd")
                    && stsd.len() >= 8 + 8 + 8
                {
                    let e = &stsd[8..];
                    t.codec = String::from_utf8_lossy(&e[4..8]).to_string();
                    if t.kind == TrackKind::Audio && e.len() >= 8 + 8 + 20 {
                        t.channels = Some(u32::from(be16(&e[8 + 8 + 8..])));
                        t.sample_rate = Some(be32(&e[8 + 8 + 16..]) >> 16);
                    } else if t.kind == TrackKind::Video && e.len() >= 8 + 8 + 20 {
                        t.size = Some((
                            u32::from(be16(&e[8 + 8 + 16..])),
                            u32::from(be16(&e[8 + 8 + 18..])),
                        ));
                    }
                }
                if let Some(stsz) = find(stbl, b"stsz")
                    && stsz.len() >= 12
                {
                    t.sample_count = Some(u64::from(be32(&stsz[8..])));
                }
                if t.kind == TrackKind::Video
                    && let Some(stts) = find(stbl, b"stts")
                    && stts.len() >= 8
                {
                    let n = be32(&stts[4..]) as usize;
                    let entries: Vec<(u32, u32)> = (0..n)
                        .take_while(|i| 8 + i * 8 + 8 <= stts.len())
                        .map(|i| (be32(&stts[8 + i * 8..]), be32(&stts[12 + i * 8..])))
                        .collect();
                    let (tm, nom, avg) = timing_from_deltas(&entries, media_ts);
                    t.timing = tm;
                    t.nominal_fps = nom;
                    t.average_fps = avg;
                }
                if t.kind == TrackKind::Video {
                    t.no_reordering = Some(no_reordering_of(stbl));
                }
            }
        }
        // edit list: leading empty edits delay the track on the movie time line; the first real edit may skip into the media (priming)
        if let Some(elst) = find(trak, b"edts").and_then(|e| find(e, b"elst"))
            && elst.len() >= 8
        {
            let v1 = elst[0] == 1;
            let n = be32(&elst[4..]) as usize;
            let (esz, mut p) = if v1 {
                (20usize, 8usize)
            } else {
                (12usize, 8usize)
            };
            let mut delay = 0.0f64;
            for _ in 0..n.min(64) {
                if p + esz > elst.len() {
                    break;
                }
                let (seg, mt) = if v1 {
                    (be64(&elst[p..]) as f64, be64(&elst[p + 8..]) as i64)
                } else {
                    (
                        f64::from(be32(&elst[p..])),
                        i64::from(be32(&elst[p + 4..]) as i32),
                    )
                };
                if mt == -1 {
                    if movie_ts > 0 {
                        delay += seg / f64::from(movie_ts);
                    }
                } else {
                    if media_ts > 0 {
                        t.first_edit_media_time_s = Some(mt as f64 / f64::from(media_ts));
                    }
                    break;
                }
                p += esz;
            }
            t.start_offset_s = Some(delay);
        }
        tracks.push(t);
    }
    ContainerInfo {
        container: Container::Mp4,
        tracks,
        duration_s: movie_dur
            .filter(|_| movie_ts > 0)
            .map(|d| d as f64 / f64::from(movie_ts)),
    }
}

fn read_mp4(f: &mut BufReader<File>, len: u64) -> Result<ContainerInfo, String> {
    let mut pos = 0u64;
    while pos + 8 <= len {
        f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        let mut h = [0u8; 16];
        let got = f.read(&mut h).map_err(|e| e.to_string())?;
        if got < 8 {
            break;
        }
        let mut size = u64::from(be32(&h));
        let mut head = 8u64;
        if size == 1 && got >= 16 {
            size = be64(&h[8..]);
            head = 16;
        } else if size == 0 {
            size = len - pos;
        }
        if size < head {
            break;
        }
        if &h[4..8] == b"moov" {
            let payload = size - head;
            if payload > MAX_MOOV_BYTES || pos + size > len {
                return Err(format!(
                    "moov box of {payload} bytes is outside the supported range"
                ));
            }
            f.seek(SeekFrom::Start(pos + head))
                .map_err(|e| e.to_string())?;
            let mut buf = vec![0u8; payload as usize];
            f.read_exact(&mut buf).map_err(|e| e.to_string())?;
            return Ok(parse_moov(&buf));
        }
        pos += size;
    }
    Err("no moov box (not an MP4, or a damaged/fragmented file)".into())
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Matroska
// ---------------------------------------------------------------------------------------------------------------------------------------------

fn read_vint(f: &mut BufReader<File>, keep_marker: bool) -> Result<(u64, usize, bool), String> {
    let mut first = [0u8; 1];
    f.read_exact(&mut first).map_err(|e| e.to_string())?;
    let len = first[0].leading_zeros() as usize + 1;
    if len > 8 {
        return Err("invalid EBML variable-length integer".into());
    }
    let mut v = if keep_marker {
        u64::from(first[0])
    } else {
        u64::from(first[0]) & ((1u64 << (8 - len)) - 1)
    };
    for _ in 1..len {
        let mut b = [0u8; 1];
        f.read_exact(&mut b).map_err(|e| e.to_string())?;
        v = (v << 8) | u64::from(b[0]);
    }
    // "unknown size" = every value bit set (only meaningful for sizes, i.e. when the length marker was removed)
    let unknown = !keep_marker && v == (1u64 << (7 * len)) - 1;
    Ok((v, len, unknown))
}

struct Elem {
    id: u64,
    /// Payload size; `None` = unknown size.
    size: Option<u64>,
    /// File position of the payload.
    start: u64,
}

fn read_elem(f: &mut BufReader<File>) -> Result<Elem, String> {
    let (id, _, _) = read_vint(f, true)?;
    let (sz, _, unknown) = read_vint(f, false)?;
    let start = f.stream_position().map_err(|e| e.to_string())?;
    Ok(Elem {
        id,
        size: (!unknown).then_some(sz),
        start,
    })
}

fn read_uint(f: &mut BufReader<File>, n: u64) -> Result<u64, String> {
    if n > 8 {
        return Err("integer element longer than 8 bytes".into());
    }
    let mut v = 0u64;
    for _ in 0..n {
        let mut b = [0u8; 1];
        f.read_exact(&mut b).map_err(|e| e.to_string())?;
        v = (v << 8) | u64::from(b[0]);
    }
    Ok(v)
}

fn read_float(f: &mut BufReader<File>, n: u64) -> Result<f64, String> {
    match n {
        4 => {
            let mut b = [0u8; 4];
            f.read_exact(&mut b).map_err(|e| e.to_string())?;
            Ok(f64::from(f32::from_be_bytes(b)))
        }
        8 => {
            let mut b = [0u8; 8];
            f.read_exact(&mut b).map_err(|e| e.to_string())?;
            Ok(f64::from_be_bytes(b))
        }
        _ => Ok(0.0),
    }
}

fn read_string(f: &mut BufReader<File>, n: u64) -> Result<String, String> {
    if n > 4096 {
        return Err("string element longer than 4096 bytes".into());
    }
    let mut b = vec![0u8; n as usize];
    f.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&b)
        .trim_end_matches('\0')
        .to_string())
}

const ID_SEGMENT: u64 = 0x1853_8067;
const ID_INFO: u64 = 0x1549_A966;
const ID_TRACKS: u64 = 0x1654_AE6B;
const ID_CLUSTER: u64 = 0x1F43_B675;
const ID_CUES: u64 = 0x1C53_BB6B;
const ID_SEEKHEAD: u64 = 0x114D_9B74;
const ID_TAGS: u64 = 0x1254_C367;
const ID_CHAPTERS: u64 = 0x1043_A770;
const ID_ATTACHMENTS: u64 = 0x1941_A469;

fn is_level1(id: u64) -> bool {
    matches!(
        id,
        ID_INFO
            | ID_TRACKS
            | ID_CLUSTER
            | ID_CUES
            | ID_SEEKHEAD
            | ID_TAGS
            | ID_CHAPTERS
            | ID_ATTACHMENTS
    )
}

#[derive(Default)]
struct MkvTrackAcc {
    number: u64,
    meta: Option<TrackMeta>,
    default_duration_ns: Option<u64>,
    times_ns: Vec<i64>,
    count: u64,
    first_ns: Option<i64>,
    last_ns: i64,
}

fn parse_track_entry(
    f: &mut BufReader<File>,
    end: u64,
    index: usize,
) -> Result<MkvTrackAcc, String> {
    let mut acc = MkvTrackAcc::default();
    let mut t = TrackMeta {
        index,
        id: 0,
        uid: None,
        kind: TrackKind::Other,
        codec: String::new(),
        language: None,
        name: None,
        size: None,
        sample_rate: None,
        channels: None,
        sample_count: None,
        duration_s: None,
        start_offset_s: None,
        first_edit_media_time_s: None,
        nominal_fps: None,
        average_fps: None,
        timing: Timing::NotVideo,
        no_reordering: None,
    };
    let mut bcp47 = None;
    while f.stream_position().map_err(|e| e.to_string())? < end {
        let e = read_elem(f)?;
        let Some(sz) = e.size else { break };
        match e.id {
            0xD7 => {
                t.id = read_uint(f, sz)?;
                acc.number = t.id;
            }
            0x73C5 => t.uid = Some(read_uint(f, sz)?),
            0x83 => {
                t.kind = match read_uint(f, sz)? {
                    1 => TrackKind::Video,
                    2 => TrackKind::Audio,
                    _ => TrackKind::Other,
                }
            }
            0x0023_E383 => acc.default_duration_ns = Some(read_uint(f, sz)?),
            0x536E => t.name = Some(read_string(f, sz)?).filter(|s| !s.is_empty()),
            0x0022_B59C => t.language = Some(read_string(f, sz)?),
            0x0022_B59D => bcp47 = Some(read_string(f, sz)?),
            0x86 => t.codec = read_string(f, sz)?,
            0xE0 => {
                let vend = e.start + sz;
                let (mut w, mut h) = (0u64, 0u64);
                while f.stream_position().map_err(|x| x.to_string())? < vend {
                    let c = read_elem(f)?;
                    let Some(cs) = c.size else { break };
                    match c.id {
                        0xB0 => w = read_uint(f, cs)?,
                        0xBA => h = read_uint(f, cs)?,
                        _ => {
                            f.seek(SeekFrom::Start(c.start + cs))
                                .map_err(|x| x.to_string())?;
                        }
                    }
                }
                t.size = Some((w as u32, h as u32));
            }
            0xE1 => {
                let aend = e.start + sz;
                while f.stream_position().map_err(|x| x.to_string())? < aend {
                    let c = read_elem(f)?;
                    let Some(cs) = c.size else { break };
                    match c.id {
                        0xB5 => t.sample_rate = Some(read_float(f, cs)?.round() as u32),
                        0x9F => t.channels = Some(read_uint(f, cs)? as u32),
                        _ => {
                            f.seek(SeekFrom::Start(c.start + cs))
                                .map_err(|x| x.to_string())?;
                        }
                    }
                }
            }
            _ => {}
        }
        f.seek(SeekFrom::Start(e.start + sz))
            .map_err(|x| x.to_string())?;
    }
    if let Some(b) = bcp47 {
        t.language = Some(b);
    }
    acc.meta = Some(t);
    Ok(acc)
}

fn read_mkv(f: &mut BufReader<File>, len: u64) -> Result<ContainerInfo, String> {
    let mut scale_ns = 1_000_000u64;
    let mut duration_ticks = None;
    let mut accs: Vec<MkvTrackAcc> = Vec::new();
    let seg_end;
    // top level: EBML header, then Segment
    loop {
        let pos = f.stream_position().map_err(|e| e.to_string())?;
        if pos >= len {
            return Err("no Segment element".into());
        }
        let e = read_elem(f)?;
        if e.id == ID_SEGMENT {
            seg_end = e.size.map_or(len, |s| (e.start + s).min(len));
            break;
        }
        let Some(sz) = e.size else {
            return Err("unknown-size top-level element before Segment".into());
        };
        f.seek(SeekFrom::Start(e.start + sz))
            .map_err(|x| x.to_string())?;
    }
    while f.stream_position().map_err(|e| e.to_string())? < seg_end {
        let e = match read_elem(f) {
            Ok(e) => e,
            Err(_) => break,
        };
        match (e.id, e.size) {
            (ID_INFO, Some(sz)) => {
                while f.stream_position().map_err(|x| x.to_string())? < e.start + sz {
                    let c = read_elem(f)?;
                    let Some(cs) = c.size else { break };
                    match c.id {
                        0x002A_D7B1 => scale_ns = read_uint(f, cs)?.max(1),
                        0x4489 => duration_ticks = Some(read_float(f, cs)?),
                        _ => {}
                    }
                    f.seek(SeekFrom::Start(c.start + cs))
                        .map_err(|x| x.to_string())?;
                }
                f.seek(SeekFrom::Start(e.start + sz))
                    .map_err(|x| x.to_string())?;
            }
            (ID_TRACKS, Some(sz)) => {
                while f.stream_position().map_err(|x| x.to_string())? < e.start + sz {
                    let c = read_elem(f)?;
                    let Some(cs) = c.size else { break };
                    if c.id == 0xAE {
                        accs.push(parse_track_entry(f, c.start + cs, accs.len())?);
                    }
                    f.seek(SeekFrom::Start(c.start + cs))
                        .map_err(|x| x.to_string())?;
                }
                f.seek(SeekFrom::Start(e.start + sz))
                    .map_err(|x| x.to_string())?;
            }
            (ID_CLUSTER, size) => {
                let end = size.map_or(seg_end, |s| (e.start + s).min(seg_end));
                let mut cluster_ts = 0i64;
                while f.stream_position().map_err(|x| x.to_string())? < end {
                    let before = f.stream_position().map_err(|x| x.to_string())?;
                    let Ok(c) = read_elem(f) else { break };
                    if size.is_none() && is_level1(c.id) {
                        f.seek(SeekFrom::Start(before)).map_err(|x| x.to_string())?;
                        break;
                    }
                    let Some(cs) = c.size else { break };
                    match c.id {
                        0xE7 => cluster_ts = read_uint(f, cs)? as i64,
                        0xA3 | 0xA1 | 0xA0 => {
                            // SimpleBlock / Block (inside BlockGroup, which is descended into by simply not skipping it)
                            if c.id == 0xA0 {
                                continue;
                            }
                            let (tn, _, _) = read_vint(f, false)?;
                            let mut tc = [0u8; 2];
                            f.read_exact(&mut tc).map_err(|x| x.to_string())?;
                            let abs =
                                (cluster_ts + i64::from(i16::from_be_bytes(tc))) * scale_ns as i64;
                            if let Some(a) = accs.iter_mut().find(|a| a.number == tn) {
                                a.count += 1;
                                a.first_ns = Some(a.first_ns.map_or(abs, |v| v.min(abs)));
                                a.last_ns = a.last_ns.max(abs);
                                if a.times_ns.len() < MAX_STORED_TIMESTAMPS
                                    && a.meta.as_ref().is_some_and(|m| m.kind == TrackKind::Video)
                                {
                                    a.times_ns.push(abs);
                                }
                            }
                        }
                        _ => {}
                    }
                    f.seek(SeekFrom::Start(c.start + cs))
                        .map_err(|x| x.to_string())?;
                }
                if let Some(s) = size {
                    f.seek(SeekFrom::Start(e.start + s))
                        .map_err(|x| x.to_string())?;
                }
            }
            (_, Some(sz)) => {
                f.seek(SeekFrom::Start(e.start + sz))
                    .map_err(|x| x.to_string())?;
            }
            (_, None) => break,
        }
    }
    let mut tracks = Vec::new();
    for mut a in accs {
        let Some(mut t) = a.meta.take() else { continue };
        t.sample_count = Some(a.count);
        t.start_offset_s = a.first_ns.map(|v| v as f64 / 1e9);
        if let Some(first) = a.first_ns
            && a.last_ns > first
        {
            t.duration_s = Some((a.last_ns - first) as f64 / 1e9);
        }
        if t.kind == TrackKind::Video {
            t.nominal_fps = a
                .default_duration_ns
                .filter(|d| *d > 0)
                .map(|d| 1e9 / d as f64);
            a.times_ns.sort_unstable();
            if a.times_ns.len() >= 3 {
                let deltas: Vec<i64> = a.times_ns.windows(2).map(|w| w[1] - w[0]).collect();
                let span = (a.times_ns[a.times_ns.len() - 1] - a.times_ns[0]) as f64 / 1e9;
                t.average_fps = (span > 0.0).then(|| (a.times_ns.len() - 1) as f64 / span);
                let (lo, hi) = (
                    deltas.iter().copied().min().unwrap_or(0),
                    deltas.iter().copied().max().unwrap_or(0),
                );
                // Matroska time stamps are multiples of the time stamp scale: jitter of one tick (plus rounding) is not variability
                let jitter_ok = (hi - lo) as u64 <= 2 * scale_ns + 1;
                t.timing = if jitter_ok { Timing::Cfr } else { Timing::Vfr };
            } else {
                t.timing = Timing::Unknown;
            }
        }
        tracks.push(t);
    }
    Ok(ContainerInfo {
        container: Container::Mkv,
        tracks,
        duration_s: duration_ticks.map(|d| d * scale_ns as f64 / 1e9),
    })
}

/// Reads the track table and timing facts of `path` (MP4 family or Matroska/WebM). Never modifies the file.
pub fn read_container(path: &Path) -> Result<ContainerInfo, String> {
    let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let mut f = BufReader::with_capacity(64 * 1024, file);
    let mut magic = [0u8; 12];
    let got = f.read(&mut magic).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    if got >= 4 && magic[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        read_mkv(&mut f, len)
    } else if got >= 12 && &magic[4..8] == b"ftyp" {
        read_mp4(&mut f, len)
    } else {
        Err("unknown container (neither ISO BMFF nor Matroska)".into())
    }
}

/// Cheap structural check done BEFORE a file is handed to a media backend (Task 008, L-41): the Media Foundation source resolver leaks about four
/// handles for every file it cannot identify (measured, linear, 200 cycles), so files that are obviously not a usable MP4/MOV or Matroska/WebM are
/// refused here. MP4: a top-level `moov` box exists; Matroska: an EBML header, a Segment and a Tracks element (before the first Cluster).
/// Reads a few headers only (no payload). Formats other than MP4/MOV/M4A and Matroska/WebM are NOT supported by this PoC and are refused too.
pub fn quick_check(path: &Path) -> Result<Container, String> {
    let file = File::open(path).map_err(|e| format!("cannot open the file: {e}"))?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let mut f = BufReader::with_capacity(16 * 1024, file);
    let mut magic = [0u8; 12];
    let got = f.read(&mut magic).map_err(|e| e.to_string())?;
    if got < 12 {
        return Err("file too short to be a media container".into());
    }
    if magic[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        // EBML header, then Segment
        let seg_end;
        loop {
            let e = read_elem(&mut f)
                .map_err(|_| "damaged Matroska: unreadable top-level element".to_string())?;
            if e.id == ID_SEGMENT {
                seg_end = e.size.map_or(len, |s| (e.start + s).min(len));
                break;
            }
            let sz = e
                .size
                .ok_or("damaged Matroska: unknown-size element before the Segment")?;
            if e.start + sz > len {
                return Err("damaged Matroska: element beyond the end of the file".into());
            }
            f.seek(SeekFrom::Start(e.start + sz))
                .map_err(|x| x.to_string())?;
        }
        let mut seen = 0;
        while f.stream_position().map_err(|x| x.to_string())? < seg_end && seen < 64 {
            seen += 1;
            let e = read_elem(&mut f)
                .map_err(|_| "damaged Matroska: unreadable level-1 element".to_string())?;
            match e.id {
                ID_TRACKS => return Ok(Container::Mkv),
                ID_CLUSTER => break,
                _ => {}
            }
            let Some(sz) = e.size else { break };
            if e.start + sz > len {
                break;
            }
            f.seek(SeekFrom::Start(e.start + sz))
                .map_err(|x| x.to_string())?;
        }
        return Err("damaged Matroska: no Tracks element before the first Cluster".into());
    }
    if &magic[4..8] == b"ftyp" {
        let mut pos = 0u64;
        while pos + 8 <= len {
            f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
            let mut h = [0u8; 16];
            let n = f.read(&mut h).map_err(|e| e.to_string())?;
            if n < 8 {
                break;
            }
            let mut size = u64::from(be32(&h));
            if size == 1 && n >= 16 {
                size = be64(&h[8..]);
            } else if size == 0 {
                size = len - pos;
            }
            if size < 8 {
                break;
            }
            if &h[4..8] == b"moov" {
                return if pos + size <= len {
                    Ok(Container::Mp4)
                } else {
                    Err("damaged MP4: the moov box is cut off".into())
                };
            }
            pos += size;
        }
        return Err("damaged MP4: no moov box (recording not finalised or file cut off)".into());
    }
    Err(
        "not an MP4/MOV or Matroska/WebM file (other containers are not supported by this PoC)"
            .into(),
    )
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Binding of container tracks to the streams a backend enumerates
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// An audio stream as the backend lists it: `(channels, sample rate)` in the backend's own order.
pub type BackendAudio = (u32, u32);

/// How a logical audio track was tied to a backend stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingBasis {
    /// Exactly one of the two possible orders is consistent with the stream properties (channels, sample rate): verified by content of metadata.
    Properties,
    /// The properties do not distinguish the tracks (identical parameters); the order rule MEASURED for this container family was applied
    /// (MP4: backend order is the reverse of the file; Matroska: same order). NOT verifiable from metadata alone.
    OrderRule,
    /// No consistent mapping: the player must not label tracks from the backend order.
    Unverified(String),
}

/// Mapping of logical audio tracks (container audio tracks in file order) to backend audio ordinals.
#[derive(Debug, Clone)]
pub struct AudioBinding {
    /// `backend_ordinal[k]` = backend audio ordinal that carries container audio track `k` (empty when unverified).
    pub backend_ordinal: Vec<usize>,
    /// Basis.
    pub basis: BindingBasis,
}

/// Binds container audio tracks to backend audio streams without assuming the backend's order.
#[must_use]
pub fn bind_audio(info: &ContainerInfo, backend: &[BackendAudio]) -> AudioBinding {
    let audio: Vec<&TrackMeta> = info
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio)
        .collect();
    let m = audio.len();
    if m != backend.len() {
        return AudioBinding {
            backend_ordinal: Vec::new(),
            basis: BindingBasis::Unverified(format!(
                "the container has {m} audio tracks, the backend lists {}",
                backend.len()
            )),
        };
    }
    let props = |t: &TrackMeta| (t.channels.unwrap_or(0), t.sample_rate.unwrap_or(0));
    let forward_ok = (0..m).all(|k| props(audio[k]) == backend[k]);
    let reverse_ok = (0..m).all(|k| props(audio[k]) == backend[m - 1 - k]);
    let forward: Vec<usize> = (0..m).collect();
    let reverse: Vec<usize> = (0..m).rev().collect();
    match (forward_ok, reverse_ok) {
        (true, true) => AudioBinding {
            backend_ordinal: if info.container == Container::Mp4 {
                reverse
            } else {
                forward
            },
            basis: BindingBasis::OrderRule,
        },
        (true, false) => AudioBinding {
            backend_ordinal: forward,
            basis: BindingBasis::Properties,
        },
        (false, true) => AudioBinding {
            backend_ordinal: reverse,
            basis: BindingBasis::Properties,
        },
        (false, false) => AudioBinding {
            backend_ordinal: Vec::new(),
            basis: BindingBasis::Unverified(
                "neither the file order nor its reverse matches the backend stream properties"
                    .into(),
            ),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_box(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(typ);
        v.extend_from_slice(payload);
        v
    }

    fn track(
        id: u32,
        handler: &[u8; 4],
        lang: u16,
        ts: u32,
        stts: &[(u32, u32)],
        elst: Option<(u32, i32)>,
    ) -> Vec<u8> {
        let mut tkhd = vec![0u8; 84];
        tkhd[12..16].copy_from_slice(&id.to_be_bytes());
        let mut mdhd = vec![0u8; 24];
        mdhd[12..16].copy_from_slice(&ts.to_be_bytes());
        mdhd[16..20].copy_from_slice(&(ts * 10).to_be_bytes());
        mdhd[20..22].copy_from_slice(&lang.to_be_bytes());
        let mut hdlr = vec![0u8; 8];
        hdlr.extend_from_slice(handler);
        hdlr.extend_from_slice(&[0u8; 12]);
        hdlr.extend_from_slice(b"Game\0");
        let mut stts_p = vec![0u8; 4];
        stts_p.extend_from_slice(&(stts.len() as u32).to_be_bytes());
        for (c, d) in stts {
            stts_p.extend_from_slice(&c.to_be_bytes());
            stts_p.extend_from_slice(&d.to_be_bytes());
        }
        let stbl = mk_box(b"stbl", &mk_box(b"stts", &stts_p));
        let minf = mk_box(b"minf", &stbl);
        let mut mdia_p = mk_box(b"mdhd", &mdhd);
        mdia_p.extend(mk_box(b"hdlr", &hdlr));
        mdia_p.extend(minf);
        let mut trak_p = mk_box(b"tkhd", &tkhd);
        if let Some((seg, mt)) = elst {
            let mut e = vec![0u8; 4];
            e.extend_from_slice(&1u32.to_be_bytes());
            e.extend_from_slice(&seg.to_be_bytes());
            e.extend_from_slice(&mt.to_be_bytes());
            e.extend_from_slice(&[0, 1, 0, 0]);
            trak_p.extend(mk_box(b"edts", &mk_box(b"elst", &e)));
        }
        trak_p.extend(mk_box(b"mdia", &mdia_p));
        mk_box(b"trak", &trak_p)
    }

    #[test]
    fn a_sample_table_without_composition_offsets_has_no_reordering() {
        let mut stsz = vec![0u8; 12];
        stsz[8..12].copy_from_slice(&5u32.to_be_bytes());
        let mut plain = mk_box(b"stts", &[0u8; 8]);
        plain.extend(mk_box(b"stsz", &stsz));
        assert!(no_reordering_of(&plain));
        // a sample table without samples (fragmented file: the real samples are in `moof`/`trun`) proves nothing
        let mut empty = mk_box(b"stts", &[0u8; 8]);
        empty.extend(mk_box(b"stsz", &[0u8; 12]));
        assert!(
            !no_reordering_of(&empty),
            "an empty sample table (fragmented MP4) is not a proof"
        );
        assert!(
            !no_reordering_of(&mk_box(b"stts", &[0u8; 8])),
            "no sample sizes, no proof"
        );
        let mut with_ctts = plain.clone();
        with_ctts.extend(mk_box(b"ctts", &[0u8; 8]));
        assert!(
            !no_reordering_of(&with_ctts),
            "B-frame streams (ctts) keep the preroll"
        );
    }

    #[test]
    fn mp4_ids_kinds_language_names_offsets_and_timing() {
        let mut mvhd = vec![0u8; 100];
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        let mut moov = mk_box(b"mvhd", &mvhd);
        // video 60 fps CFR (ts 6000, delta 100); one audio track with a 250 ms empty edit; one video with variable durations
        moov.extend(track(1, b"vide", 0x55C4, 6000, &[(600, 100)], None));
        moov.extend(track(
            2,
            b"soun",
            0x15C7,
            48000,
            &[(100, 1024)],
            Some((250, -1)),
        ));
        moov.extend(track(
            3,
            b"vide",
            0x55C4,
            6000,
            &[(300, 100), (200, 150), (100, 50)],
            None,
        ));
        let info = parse_moov(&moov);
        assert_eq!(info.tracks.len(), 3);
        assert_eq!(info.tracks[0].id, 1);
        assert_eq!(info.tracks[0].kind, TrackKind::Video);
        assert_eq!(info.tracks[0].timing, Timing::Cfr);
        assert!((info.tracks[0].nominal_fps.unwrap() - 60.0).abs() < 1e-9);
        assert_eq!(info.tracks[1].id, 2);
        assert_eq!(info.tracks[1].kind, TrackKind::Audio);
        assert_eq!(info.tracks[1].language.as_deref(), Some("eng"));
        assert_eq!(info.tracks[1].name.as_deref(), Some("Game"));
        assert!((info.tracks[1].start_offset_s.unwrap() - 0.25).abs() < 1e-9);
        assert_eq!(info.tracks[2].timing, Timing::Vfr);
        assert!(info.tracks[2].average_fps.unwrap() < info.tracks[2].nominal_fps.unwrap());
    }

    #[test]
    fn malformed_boxes_do_not_panic() {
        assert!(boxes(&[0, 0, 0, 3, b'a', b'b', b'c', b'd']).is_empty());
        assert!(boxes(&[0xFF, 0xFF, 0xFF, 0xFF, b'm', b'o', b'o', b'v', 0, 0]).is_empty());
        let info = parse_moov(&[1, 2, 3]);
        assert!(info.tracks.is_empty());
    }

    #[test]
    fn quick_check_refuses_files_that_are_not_usable_containers() {
        let dir = std::env::temp_dir().join(format!("mf-quick-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let p = dir.join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        };
        assert!(quick_check(&write("empty.mp4", &[])).is_err());
        assert!(quick_check(&write("garbage.mp4", &[7u8; 5000])).is_err());
        // ftyp without moov (recording cut off before it was finalised)
        let mut ftyp = mk_box(b"ftyp", b"isom\0\0\0\0isom");
        ftyp.extend(mk_box(b"mdat", &[0u8; 100]));
        assert!(quick_check(&write("nomoov.mp4", &ftyp)).is_err());
        // ftyp + mdat + moov
        ftyp.extend(mk_box(b"moov", &[0u8; 16]));
        assert_eq!(
            quick_check(&write("ok.mp4", &ftyp)).unwrap(),
            Container::Mp4
        );
        // EBML header only
        assert!(
            quick_check(&write(
                "cut.mkv",
                &[0x1A, 0x45, 0xDF, 0xA3, 0x80, 0, 0, 0, 0, 0, 0, 0]
            ))
            .is_err()
        );
        assert!(quick_check(&dir.join("missing.mp4")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn language_decoding() {
        assert_eq!(language_code(0x15C7).as_deref(), Some("eng"));
        assert_eq!(language_code(0x55C4).as_deref(), Some("und"));
        assert_eq!(language_code(0), None);
    }

    fn info_with_audio(container: Container, params: &[(u32, u32)]) -> ContainerInfo {
        let tracks = params
            .iter()
            .enumerate()
            .map(|(i, (ch, rate))| TrackMeta {
                index: i,
                id: i as u64 + 1,
                uid: None,
                kind: TrackKind::Audio,
                codec: "mp4a".into(),
                language: None,
                name: None,
                size: None,
                sample_rate: Some(*rate),
                channels: Some(*ch),
                sample_count: None,
                duration_s: None,
                start_offset_s: None,
                first_edit_media_time_s: None,
                nominal_fps: None,
                average_fps: None,
                timing: Timing::NotVideo,
                no_reordering: None,
            })
            .collect();
        ContainerInfo {
            container,
            tracks,
            duration_s: None,
        }
    }

    #[test]
    fn binding_uses_properties_when_they_distinguish_and_the_rule_otherwise() {
        // distinct properties: the reverse order of the backend is detected from them, for either container family
        let info = info_with_audio(
            Container::Mp4,
            &[(1, 48000), (2, 44100), (2, 48000), (1, 32000)],
        );
        let b = bind_audio(&info, &[(1, 32000), (2, 48000), (2, 44100), (1, 48000)]);
        assert_eq!(b.basis, BindingBasis::Properties);
        assert_eq!(b.backend_ordinal, vec![3, 2, 1, 0]);
        let b = bind_audio(&info, &[(1, 48000), (2, 44100), (2, 48000), (1, 32000)]);
        assert_eq!(b.basis, BindingBasis::Properties);
        assert_eq!(b.backend_ordinal, vec![0, 1, 2, 3]);
        // identical properties: the measured rule of the container family
        let same = [(2, 48000); 4];
        assert_eq!(
            bind_audio(&info_with_audio(Container::Mp4, &same), &same).backend_ordinal,
            vec![3, 2, 1, 0]
        );
        assert_eq!(
            bind_audio(&info_with_audio(Container::Mkv, &same), &same).backend_ordinal,
            vec![0, 1, 2, 3]
        );
        assert_eq!(
            bind_audio(&info_with_audio(Container::Mp4, &same), &same).basis,
            BindingBasis::OrderRule
        );
    }

    #[test]
    fn binding_refuses_inconsistent_input() {
        let info = info_with_audio(Container::Mp4, &[(1, 48000), (2, 44100)]);
        let b = bind_audio(&info, &[(2, 48000), (2, 48000)]);
        assert!(matches!(b.basis, BindingBasis::Unverified(_)));
        assert!(b.backend_ordinal.is_empty());
        let b = bind_audio(&info, &[(1, 48000)]);
        assert!(matches!(b.basis, BindingBasis::Unverified(_)));
    }
}
