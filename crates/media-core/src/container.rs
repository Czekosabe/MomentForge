//! Hardened, read-only structural reader for MP4/MOV (ISO BMFF) and Matroska/WebM.
//!
//! Derived from the Phase 01 reader (`poc/playback-poc/src/container.rs`, frozen with the P01-G baseline) with the changes the Phase 02-A review
//! found necessary before pointing it at an arbitrary user library (every one is covered by a test in `tests/hostile.rs`):
//!
//! * MP4 top-level walk: `pos += size` could overflow (a 64-bit `largesize` near `u64::MAX` panics in debug builds and wraps in release, which
//!   can loop forever). Now checked, a box smaller than its header is damage, and the number of top-level boxes is bounded.
//! * `moov` is read into memory only up to `ContainerLimits::max_moov_bytes` (default 64 MiB, was 256 MiB), sub-box lists are bounded.
//! * Frame-timing statistics are accumulated in 128-bit integers over a bounded set of distinct frame durations (the PoC summed `u64` products
//!   over an unbounded list: overflow for hostile `stts` tables, up to `moov`-size memory).
//! * Matroska: the number of tracks is bounded; the time-stamp scale is range-checked and block times are computed with checked arithmetic
//!   (the PoC multiplied unchecked `i64`s); the scan of clusters is **bounded** (`max_mkv_blocks`) instead of walking every block of a multi-GB
//!   file, so probing cost no longer grows with the recording length; statistics that would be wrong after a bounded scan are left unknown.
//! * Every loop checks the `Budget` (cancel flag + wall-clock deadline).
//! * Extra facts: recording date (`mvhd` creation time / Matroska `DateUTC`), WebM `DocType`, fragment duration (`mehd`).
//!
//! Not a general demuxer: no sample data is read; fragmented MP4 timing and encrypted files are reported as `Unknown`.

use crate::budget::{Budget, Stop};
use crate::model::ContainerKind;
use crate::probe::ProbeError;
use std::io::{BufReader, Read, Seek, SeekFrom};

/// Safety limits of one container read.
#[derive(Debug, Clone)]
pub struct ContainerLimits {
    /// Largest `moov` payload read into memory.
    pub max_moov_bytes: u64,
    /// Tracks kept; the rest are ignored (and reported through `tracks_truncated`).
    pub max_tracks: usize,
    /// Matroska blocks examined for timing statistics (all tracks together).
    pub max_mkv_blocks: u64,
    /// Top-level boxes/elements examined while looking for `moov` / `Segment`.
    pub max_top_level: u32,
    /// Level-1 elements examined inside a Matroska segment.
    pub max_level1: u32,
}

impl Default for ContainerLimits {
    fn default() -> Self {
        Self {
            max_moov_bytes: 64 * 1024 * 1024,
            max_tracks: 64,
            max_mkv_blocks: 20_000,
            max_top_level: 4096,
            max_level1: 100_000,
        }
    }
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
    /// All frame durations equal (within the container's resolution).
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
    /// Container track id (MP4 `track_ID`, Matroska `TrackNumber`); 0 when absent.
    pub id: u64,
    /// Matroska `TrackUID`.
    pub uid: Option<u64>,
    /// Kind.
    pub kind: TrackKind,
    /// MP4 sample entry FourCC or Matroska `CodecID`.
    pub codec: String,
    /// Language as written.
    pub language: Option<String>,
    /// Track name written by the recorder.
    pub name: Option<String>,
    /// Video size.
    pub size: Option<(u32, u32)>,
    /// Audio sample rate (Hz).
    pub sample_rate: Option<u32>,
    /// Audio channels.
    pub channels: Option<u32>,
    /// Samples (MP4) / blocks (Matroska, only when the whole file was scanned).
    pub sample_count: Option<u64>,
    /// Track duration in seconds.
    pub duration_s: Option<f64>,
    /// Nominal frame rate declared by the container.
    pub nominal_fps: Option<f64>,
    /// Average frame rate from the real time stamps (Matroska: from the examined blocks).
    pub average_fps: Option<f64>,
    /// Constant or variable frame rate.
    pub timing: Timing,
}

impl TrackMeta {
    fn new(index: usize) -> Self {
        Self {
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
            nominal_fps: None,
            average_fps: None,
            timing: Timing::NotVideo,
        }
    }
}

/// Result of reading the structure of one file.
#[derive(Debug, Clone)]
pub struct ContainerInfo {
    /// Container family.
    pub kind: ContainerKind,
    /// Tracks in file order (at most `max_tracks`).
    pub tracks: Vec<TrackMeta>,
    /// Movie duration in seconds, if stated or derivable.
    pub duration_s: Option<f64>,
    /// Recording date, Unix seconds, if the file states a plausible one.
    pub created_unix_s: Option<i64>,
    /// More tracks existed than `max_tracks`.
    pub tracks_truncated: bool,
    /// The Matroska block scan stopped at `max_mkv_blocks`.
    pub scan_truncated: bool,
    /// Notes about values that were derived or dropped.
    pub notes: Vec<String>,
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------------------------------------------------------------------------

fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}
fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}
fn be64(b: &[u8]) -> u64 {
    u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

fn io_err(e: &std::io::Error) -> ProbeError {
    if e.kind() == std::io::ErrorKind::UnexpectedEof {
        ProbeError::Damaged("file ends inside a structure (cut off or not finalised)".into())
    } else {
        ProbeError::Io(e.to_string())
    }
}

impl From<Stop> for ProbeError {
    fn from(s: Stop) -> Self {
        match s {
            Stop::Cancelled => Self::Cancelled,
            Stop::TimedOut => Self::TimedOut,
        }
    }
}

/// 1904-01-01 → 1970-01-01 in seconds.
const MAC_TO_UNIX_S: i64 = 2_082_844_800;
/// 2001-01-01 → 1970-01-01 in seconds (Matroska `DateUTC` epoch).
const MKV_TO_UNIX_S: i64 = 978_307_200;
/// Earliest plausible recording date: 1995-01-01.
const MIN_PLAUSIBLE_UNIX_S: i64 = 788_918_400;

fn plausible_unix(secs: i64) -> Option<i64> {
    // "not later than tomorrow" uses the system clock; a file from the future is unknown, not a date
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())?;
    (secs >= MIN_PLAUSIBLE_UNIX_S && secs <= now.saturating_add(86_400)).then_some(secs)
}

/// Buffered reader with the file length and the budget.
struct Rd<'a, R: Read + Seek> {
    f: BufReader<R>,
    len: u64,
    bud: &'a Budget,
}

impl<R: Read + Seek> Rd<'_, R> {
    fn pos(&mut self) -> Result<u64, ProbeError> {
        self.f.stream_position().map_err(|e| io_err(&e))
    }
    fn seek(&mut self, to: u64) -> Result<(), ProbeError> {
        self.f
            .seek(SeekFrom::Start(to.min(self.len)))
            .map(|_| ())
            .map_err(|e| io_err(&e))
    }
    /// Reads up to `buf.len()` bytes at `pos`.
    fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> Result<usize, ProbeError> {
        self.seek(pos)?;
        let mut got = 0;
        while got < buf.len() {
            match self.f.read(&mut buf[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(io_err(&e)),
            }
        }
        Ok(got)
    }
    fn byte(&mut self) -> Result<u8, ProbeError> {
        let mut b = [0u8; 1];
        self.f.read_exact(&mut b).map_err(|e| io_err(&e))?;
        Ok(b[0])
    }
    fn vint(&mut self, keep_marker: bool) -> Result<(u64, bool), ProbeError> {
        let first = self.byte()?;
        let len = first.leading_zeros() as usize + 1;
        if len > 8 {
            return Err(ProbeError::Damaged(
                "invalid EBML variable-length integer".into(),
            ));
        }
        let mut v = if keep_marker {
            u64::from(first)
        } else {
            u64::from(first) & ((1u64 << (8 - len)) - 1)
        };
        for _ in 1..len {
            v = (v << 8) | u64::from(self.byte()?);
        }
        // "unknown size" = every value bit set (only meaningful once the length marker was removed)
        let unknown = !keep_marker && v == (1u64 << (7 * len)) - 1;
        Ok((v, unknown))
    }
    fn elem(&mut self) -> Result<Elem, ProbeError> {
        self.bud.check()?;
        let (id, _) = self.vint(true)?;
        let (sz, unknown) = self.vint(false)?;
        let start = self.pos()?;
        Ok(Elem {
            id,
            size: (!unknown).then_some(sz),
            start,
        })
    }
    fn uint(&mut self, n: u64) -> Result<u64, ProbeError> {
        if n > 8 {
            return Err(ProbeError::Damaged(
                "integer element longer than 8 bytes".into(),
            ));
        }
        let mut v = 0u64;
        for _ in 0..n {
            v = (v << 8) | u64::from(self.byte()?);
        }
        Ok(v)
    }
    fn float(&mut self, n: u64) -> Result<f64, ProbeError> {
        match n {
            4 => {
                let mut b = [0u8; 4];
                self.f.read_exact(&mut b).map_err(|e| io_err(&e))?;
                Ok(f64::from(f32::from_be_bytes(b)))
            }
            8 => {
                let mut b = [0u8; 8];
                self.f.read_exact(&mut b).map_err(|e| io_err(&e))?;
                Ok(f64::from_be_bytes(b))
            }
            _ => Ok(0.0),
        }
    }
    fn string(&mut self, n: u64) -> Result<String, ProbeError> {
        if n > 4096 {
            return Err(ProbeError::Damaged(
                "string element longer than 4096 bytes".into(),
            ));
        }
        let mut b = vec![0u8; usize::try_from(n).unwrap_or(0)];
        self.f.read_exact(&mut b).map_err(|e| io_err(&e))?;
        Ok(String::from_utf8_lossy(&b)
            .trim_end_matches('\0')
            .to_string())
    }
}

struct Elem {
    id: u64,
    /// Payload size; `None` = unknown size.
    size: Option<u64>,
    /// File position of the payload.
    start: u64,
}

impl Elem {
    fn end(&self, cap: u64) -> u64 {
        self.size
            .map_or(cap, |s| self.start.saturating_add(s).min(cap))
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// MP4
// ---------------------------------------------------------------------------------------------------------------------------------------------

/// Boxes of one level: `(type, payload)`; a malformed size ends the iteration; at most `max` boxes.
fn boxes(buf: &[u8], max: usize) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut p = 0usize;
    while p + 8 <= buf.len() && out.len() < max {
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
        let Ok(size) = usize::try_from(size) else {
            break;
        };
        if size < head || size > buf.len() - p {
            break;
        }
        out.push((typ, &buf[p + head..p + size]));
        p += size;
    }
    out
}

const BOX_LIST_MAX: usize = 1 << 16;

fn find<'a>(buf: &'a [u8], typ: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(buf, BOX_LIST_MAX)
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

/// Frame timing from the `stts` table, accumulated in 128-bit integers over at most 64 distinct frame durations.
fn timing_from_stts(stts: &[u8], timescale: u32) -> (Timing, Option<f64>, Option<f64>) {
    const MAX_DISTINCT: usize = 64;
    if stts.len() < 8 || timescale == 0 {
        return (Timing::Unknown, None, None);
    }
    let n = be32(&stts[4..]) as usize;
    let avail = (stts.len() - 8) / 8;
    let mut agg: Vec<(u64, u32)> = Vec::new(); // (sample count, delta)
    let mut too_many = false;
    let (mut total, mut ticks) = (0u128, 0u128);
    for i in 0..n.min(avail) {
        let c = u64::from(be32(&stts[8 + i * 8..]));
        let d = be32(&stts[12 + i * 8..]);
        total += u128::from(c);
        ticks += u128::from(c) * u128::from(d);
        if let Some(e) = agg.iter_mut().find(|e| e.1 == d) {
            e.0 += c;
        } else if agg.len() < MAX_DISTINCT {
            agg.push((c, d));
        } else {
            too_many = true;
        }
    }
    if total == 0 || ticks == 0 {
        return (Timing::Unknown, None, None);
    }
    let mode = agg.iter().max_by_key(|(c, _)| *c).map_or(0, |(_, d)| *d);
    let nominal = (mode > 0).then(|| f64::from(timescale) / f64::from(mode));
    let average = Some(total as f64 * f64::from(timescale) / ticks as f64);
    // a single odd last duration is common (muxers round the last sample); anything else that differs makes the stream variable
    let minority: u128 = agg
        .iter()
        .filter(|(_, d)| *d != mode)
        .map(|(c, _)| u128::from(*c))
        .sum();
    let timing = if too_many {
        Timing::Vfr
    } else if minority == 0 || (minority <= 1 && total > 2) {
        Timing::Cfr
    } else {
        Timing::Vfr
    };
    (timing, nominal, average)
}

fn parse_trak(trak: &[u8], index: usize) -> TrackMeta {
    let mut t = TrackMeta::new(index);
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
            if ts > 0 && dur > 0 {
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
                let raw = &hdlr[24..hdlr.len().min(24 + 256)];
                let name = String::from_utf8_lossy(raw)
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
            {
                let (tm, nom, avg) = timing_from_stts(stts, media_ts);
                t.timing = tm;
                t.nominal_fps = nom;
                t.average_fps = avg;
            }
        }
    }
    t
}

fn parse_moov(moov: &[u8], lim: &ContainerLimits) -> ContainerInfo {
    let mut notes = Vec::new();
    let (mut movie_ts, mut movie_dur, mut created) = (0u32, None, None);
    if let Some(mvhd) = find(moov, b"mvhd")
        && mvhd.len() >= 20
    {
        let v1 = mvhd[0] == 1;
        if v1 && mvhd.len() >= 32 {
            created = Some(be64(&mvhd[4..]));
            movie_ts = be32(&mvhd[20..]);
            movie_dur = Some(be64(&mvhd[24..]));
        } else if !v1 {
            created = Some(u64::from(be32(&mvhd[4..])));
            movie_ts = be32(&mvhd[12..]);
            movie_dur = Some(u64::from(be32(&mvhd[16..])));
        }
    }
    // fragmented files state the duration (if at all) in `mvex/mehd`, and `mvhd` carries 0
    if movie_dur.is_none_or(|d| d == 0)
        && let Some(mehd) = find(moov, b"mvex").and_then(|m| find(m, b"mehd"))
        && mehd.len() >= 8
    {
        movie_dur = Some(if mehd[0] == 1 && mehd.len() >= 12 {
            be64(&mehd[4..])
        } else {
            u64::from(be32(&mehd[4..]))
        });
        notes.push("duration from the fragment header (mehd)".into());
    }
    let mut tracks = Vec::new();
    let mut truncated = false;
    for (typ, trak) in boxes(moov, BOX_LIST_MAX) {
        if &typ != b"trak" {
            continue;
        }
        if tracks.len() >= lim.max_tracks {
            truncated = true;
            break;
        }
        tracks.push(parse_trak(trak, tracks.len()));
    }
    // a duration of 0 means "not stated" (fragmented or live-written files), not "empty"
    let duration_s = movie_dur
        .filter(|d| *d > 0 && movie_ts > 0)
        .map(|d| d as f64 / f64::from(movie_ts));
    let created_unix_s = created
        .filter(|c| *c > 0)
        .and_then(|c| i64::try_from(c).ok())
        .and_then(|c| plausible_unix(c - MAC_TO_UNIX_S));
    ContainerInfo {
        kind: ContainerKind::Mp4,
        tracks,
        duration_s,
        created_unix_s,
        tracks_truncated: truncated,
        scan_truncated: false,
        notes,
    }
}

/// Finds the top-level `moov` box: `(payload start, payload length)`.
fn find_moov<R: Read + Seek>(
    rd: &mut Rd<'_, R>,
    lim: &ContainerLimits,
) -> Result<(u64, u64), ProbeError> {
    let mut pos = 0u64;
    let mut seen = 0u32;
    while pos.checked_add(8).is_some_and(|e| e <= rd.len) {
        rd.bud.check()?;
        seen += 1;
        if seen > lim.max_top_level {
            return Err(ProbeError::LimitExceeded(format!(
                "more than {} top-level boxes before `moov`",
                lim.max_top_level
            )));
        }
        let mut h = [0u8; 16];
        let n = rd.read_at(pos, &mut h)?;
        if n < 8 {
            break;
        }
        let mut size = u64::from(be32(&h));
        let mut head = 8u64;
        if size == 1 {
            if n < 16 {
                break;
            }
            size = be64(&h[8..]);
            head = 16;
        } else if size == 0 {
            size = rd.len - pos;
        }
        if size < head {
            return Err(ProbeError::Damaged(
                "box smaller than its own header".into(),
            ));
        }
        let Some(end) = pos.checked_add(size) else {
            return Err(ProbeError::Damaged(
                "box size overflows the file offset range".into(),
            ));
        };
        if &h[4..8] == b"moov" {
            if end > rd.len {
                return Err(ProbeError::Damaged("the moov box is cut off".into()));
            }
            return Ok((pos + head, size - head));
        }
        if end > rd.len {
            break; // a box that runs past the end of the file (cut-off mdat): nothing follows it
        }
        pos = end;
    }
    Err(ProbeError::Damaged(
        "no moov box (recording not finalised or file cut off)".into(),
    ))
}

fn read_mp4<R: Read + Seek>(
    rd: &mut Rd<'_, R>,
    lim: &ContainerLimits,
) -> Result<ContainerInfo, ProbeError> {
    let (start, len) = find_moov(rd, lim)?;
    if len > lim.max_moov_bytes {
        return Err(ProbeError::LimitExceeded(format!(
            "moov box of {len} bytes exceeds the limit of {} bytes",
            lim.max_moov_bytes
        )));
    }
    let n = usize::try_from(len)
        .map_err(|_| ProbeError::LimitExceeded("moov does not fit in memory".into()))?;
    let mut buf = vec![0u8; n];
    rd.seek(start)?;
    rd.f.read_exact(&mut buf).map_err(|e| io_err(&e))?;
    rd.bud.check()?;
    Ok(parse_moov(&buf, lim))
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Matroska
// ---------------------------------------------------------------------------------------------------------------------------------------------

const ID_EBML: u64 = 0x1A45_DFA3;
const ID_DOCTYPE: u64 = 0x4282;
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

fn parse_track_entry<R: Read + Seek>(
    rd: &mut Rd<'_, R>,
    end: u64,
    index: usize,
) -> Result<MkvTrackAcc, ProbeError> {
    let mut acc = MkvTrackAcc::default();
    let mut t = TrackMeta::new(index);
    let mut bcp47 = None;
    while rd.pos()? < end {
        let e = rd.elem()?;
        let Some(sz) = e.size else { break };
        match e.id {
            0xD7 => {
                t.id = rd.uint(sz)?;
                acc.number = t.id;
            }
            0x73C5 => t.uid = Some(rd.uint(sz)?),
            0x83 => {
                t.kind = match rd.uint(sz)? {
                    1 => TrackKind::Video,
                    2 => TrackKind::Audio,
                    _ => TrackKind::Other,
                }
            }
            0x0023_E383 => acc.default_duration_ns = Some(rd.uint(sz)?),
            0x536E => t.name = Some(rd.string(sz)?).filter(|s| !s.is_empty()),
            0x0022_B59C => t.language = Some(rd.string(sz)?),
            0x0022_B59D => bcp47 = Some(rd.string(sz)?),
            0x86 => t.codec = rd.string(sz)?,
            0xE0 => {
                let vend = e.start.saturating_add(sz);
                let (mut w, mut h) = (0u64, 0u64);
                while rd.pos()? < vend {
                    let c = rd.elem()?;
                    let Some(cs) = c.size else { break };
                    match c.id {
                        0xB0 => w = rd.uint(cs)?,
                        0xBA => h = rd.uint(cs)?,
                        _ => rd.seek(c.start.saturating_add(cs))?,
                    }
                }
                t.size = Some((u32::try_from(w).unwrap_or(0), u32::try_from(h).unwrap_or(0)));
            }
            0xE1 => {
                let aend = e.start.saturating_add(sz);
                while rd.pos()? < aend {
                    let c = rd.elem()?;
                    let Some(cs) = c.size else { break };
                    match c.id {
                        0xB5 => {
                            let hz = rd.float(cs)?;
                            if hz.is_finite() && (0.0..=1.0e7).contains(&hz) {
                                t.sample_rate = Some(hz.round() as u32);
                            }
                        }
                        0x9F => t.channels = u32::try_from(rd.uint(cs)?).ok(),
                        _ => rd.seek(c.start.saturating_add(cs))?,
                    }
                }
            }
            _ => {}
        }
        rd.seek(e.start.saturating_add(sz))?;
    }
    if let Some(b) = bcp47 {
        t.language = Some(b);
    }
    acc.meta = Some(t);
    Ok(acc)
}

fn read_mkv<R: Read + Seek>(
    rd: &mut Rd<'_, R>,
    lim: &ContainerLimits,
) -> Result<ContainerInfo, ProbeError> {
    let len = rd.len;
    let mut scale_ns = 1_000_000u64;
    let mut duration_ticks: Option<f64> = None;
    let mut date_ns: Option<i64> = None;
    let mut accs: Vec<MkvTrackAcc> = Vec::new();
    let mut tracks_truncated = false;
    let mut scan_truncated = false;
    let mut doctype = String::new();
    let mut notes = Vec::new();
    let seg_end;
    // top level: EBML header, then Segment
    let mut top = 0u32;
    loop {
        top += 1;
        if top > lim.max_top_level {
            return Err(ProbeError::LimitExceeded(
                "too many top-level Matroska elements before the Segment".into(),
            ));
        }
        if rd.pos()? >= len {
            return Err(ProbeError::Damaged("no Segment element".into()));
        }
        let e = rd.elem()?;
        if e.id == ID_SEGMENT {
            seg_end = e.end(len);
            break;
        }
        let Some(sz) = e.size else {
            return Err(ProbeError::Damaged(
                "unknown-size top-level element before the Segment".into(),
            ));
        };
        if e.id == ID_EBML {
            let hend = e.start.saturating_add(sz).min(len);
            let mut n = 0;
            while rd.pos()? < hend && n < 64 {
                n += 1;
                let c = rd.elem()?;
                let Some(cs) = c.size else { break };
                if c.id == ID_DOCTYPE {
                    doctype = rd.string(cs)?;
                }
                rd.seek(c.start.saturating_add(cs))?;
            }
        }
        rd.seek(e.start.saturating_add(sz))?;
    }
    let mut level1 = 0u32;
    let mut blocks = 0u64;
    'segment: while rd.pos()? < seg_end {
        level1 += 1;
        if level1 > lim.max_level1 {
            scan_truncated = true;
            break;
        }
        let Ok(e) = rd.elem() else { break };
        match (e.id, e.size) {
            (ID_INFO, Some(sz)) => {
                let iend = e.start.saturating_add(sz);
                while rd.pos()? < iend {
                    let c = rd.elem()?;
                    let Some(cs) = c.size else { break };
                    match c.id {
                        0x002A_D7B1 => scale_ns = rd.uint(cs)?,
                        0x4489 => duration_ticks = Some(rd.float(cs)?),
                        0x4461 => {
                            // DateUTC: signed 64-bit nanoseconds since 2001-01-01
                            date_ns = Some(rd.uint(cs)? as i64);
                        }
                        _ => {}
                    }
                    rd.seek(c.start.saturating_add(cs))?;
                }
                rd.seek(iend)?;
            }
            (ID_TRACKS, Some(sz)) => {
                let tend = e.start.saturating_add(sz);
                while rd.pos()? < tend {
                    let c = rd.elem()?;
                    let Some(cs) = c.size else { break };
                    if c.id == 0xAE {
                        if accs.len() >= lim.max_tracks {
                            tracks_truncated = true;
                        } else {
                            let idx = accs.len();
                            accs.push(parse_track_entry(rd, c.start.saturating_add(cs), idx)?);
                        }
                    }
                    rd.seek(c.start.saturating_add(cs))?;
                }
                rd.seek(tend)?;
            }
            (ID_CLUSTER, size) => {
                if !(1..=1_000_000_000).contains(&scale_ns) {
                    return Err(ProbeError::Damaged(format!(
                        "implausible timestamp scale {scale_ns} ns"
                    )));
                }
                let end = e.end(seg_end);
                let mut cluster_ts = 0i64;
                while rd.pos()? < end {
                    let before = rd.pos()?;
                    let Ok(c) = rd.elem() else { break };
                    if size.is_none() && is_level1(c.id) {
                        rd.seek(before)?;
                        break;
                    }
                    let Some(cs) = c.size else { break };
                    match c.id {
                        0xE7 => cluster_ts = i64::try_from(rd.uint(cs)?).unwrap_or(0),
                        0xA0 => continue, // BlockGroup: descend by not skipping it
                        0xA3 | 0xA1 => {
                            let (tn, _) = rd.vint(false)?;
                            let mut tc = [0u8; 2];
                            rd.f.read_exact(&mut tc).map_err(|x| io_err(&x))?;
                            blocks += 1;
                            let abs = (i128::from(cluster_ts) + i128::from(i16::from_be_bytes(tc)))
                                * i128::from(scale_ns);
                            let abs = i64::try_from(abs).map_err(|_| {
                                ProbeError::Damaged("block time stamp out of range".into())
                            })?;
                            if let Some(a) = accs.iter_mut().find(|a| a.number == tn) {
                                a.count += 1;
                                a.first_ns = Some(a.first_ns.map_or(abs, |v| v.min(abs)));
                                a.last_ns = a.last_ns.max(abs);
                                if a.meta.as_ref().is_some_and(|m| m.kind == TrackKind::Video)
                                    && a.times_ns.len()
                                        < usize::try_from(lim.max_mkv_blocks).unwrap_or(usize::MAX)
                                {
                                    a.times_ns.push(abs);
                                }
                            }
                            if blocks >= lim.max_mkv_blocks {
                                scan_truncated = true;
                                break 'segment;
                            }
                        }
                        _ => {}
                    }
                    rd.seek(c.start.saturating_add(cs))?;
                }
                if size.is_some() {
                    rd.seek(end)?;
                }
            }
            (_, Some(sz)) => rd.seek(e.start.saturating_add(sz))?,
            (_, None) => break,
        }
    }
    if !(1..=1_000_000_000).contains(&scale_ns) {
        // only reachable for files without clusters; the scale still must be sane to interpret the duration
        return Err(ProbeError::Damaged(format!(
            "implausible timestamp scale {scale_ns} ns"
        )));
    }
    let mut tracks = Vec::new();
    let mut max_track_dur: Option<f64> = None;
    for mut a in accs {
        let Some(mut t) = a.meta.take() else { continue };
        if !scan_truncated {
            t.sample_count = Some(a.count);
            if let Some(first) = a.first_ns
                && a.last_ns > first
            {
                let d = a.last_ns.saturating_sub(first) as f64 / 1e9;
                t.duration_s = Some(d);
                max_track_dur = Some(max_track_dur.map_or(d, |m: f64| m.max(d)));
            }
        }
        if t.kind == TrackKind::Video {
            t.nominal_fps = a
                .default_duration_ns
                .filter(|d| *d > 0)
                .map(|d| 1e9 / d as f64);
            a.times_ns.sort_unstable();
            if a.times_ns.len() >= 3 {
                let first = a.times_ns[0];
                let last = a.times_ns[a.times_ns.len() - 1];
                let span = last.saturating_sub(first) as f64 / 1e9;
                t.average_fps = (span > 0.0).then(|| (a.times_ns.len() - 1) as f64 / span);
                let (mut lo, mut hi) = (i64::MAX, i64::MIN);
                for w in a.times_ns.windows(2) {
                    let d = w[1].saturating_sub(w[0]);
                    lo = lo.min(d);
                    hi = hi.max(d);
                }
                // Matroska time stamps are multiples of the time stamp scale: jitter of one tick (plus rounding) is not variability
                let spread = u64::try_from(hi.saturating_sub(lo)).unwrap_or(u64::MAX);
                t.timing = if spread <= scale_ns.saturating_mul(2).saturating_add(1) {
                    Timing::Cfr
                } else {
                    Timing::Vfr
                };
            } else {
                t.timing = Timing::Unknown;
            }
        }
        tracks.push(t);
    }
    let mut duration_s = duration_ticks
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| d * scale_ns as f64 / 1e9);
    if duration_s.is_none() && !scan_truncated && max_track_dur.is_some() {
        duration_s = max_track_dur;
        notes.push("duration derived from the last block start (the segment states none)".into());
    }
    let created_unix_s = date_ns
        .map(|ns| ns.div_euclid(1_000_000_000))
        .and_then(|s| s.checked_add(MKV_TO_UNIX_S))
        .and_then(plausible_unix);
    Ok(ContainerInfo {
        kind: if doctype.eq_ignore_ascii_case("webm") {
            ContainerKind::WebM
        } else {
            ContainerKind::Matroska
        },
        tracks,
        duration_s,
        created_unix_s,
        tracks_truncated,
        scan_truncated,
        notes,
    })
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// entry points
// ---------------------------------------------------------------------------------------------------------------------------------------------

const MKV_MAGIC: [u8; 4] = [0x1A, 0x45, 0xDF, 0xA3];

/// Reads the track table and timing facts of a stream of `len` bytes. Never writes; bounded in memory, work and time.
///
/// # Errors
/// `Unsupported` for other formats, `Damaged` for cut-off/inconsistent structures, `LimitExceeded`, `Io`, `Cancelled`, `TimedOut`.
pub fn read_container<R: Read + Seek>(
    reader: R,
    len: u64,
    lim: &ContainerLimits,
    bud: &Budget,
) -> Result<ContainerInfo, ProbeError> {
    let mut rd = Rd {
        f: BufReader::with_capacity(64 * 1024, reader),
        len,
        bud,
    };
    let mut magic = [0u8; 12];
    let got = rd.read_at(0, &mut magic)?;
    rd.seek(0)?;
    if got < 12 {
        return Err(ProbeError::Damaged(
            "file too short to be a media container".into(),
        ));
    }
    if magic[..4] == MKV_MAGIC {
        read_mkv(&mut rd, lim)
    } else if &magic[4..8] == b"ftyp" {
        read_mp4(&mut rd, lim)
    } else {
        Err(ProbeError::NotSupported(
            "neither ISO BMFF (MP4/MOV) nor Matroska/WebM".into(),
        ))
    }
}

/// Cheap structural check done BEFORE a file is handed to a media backend (L-41: the Media Foundation source resolver leaks about four
/// handles for every file it cannot identify). MP4: a complete top-level `moov` box; Matroska: an EBML header, a Segment and a Tracks element
/// before the first Cluster. Reads a few headers only.
///
/// # Errors
/// Same classes as `read_container`.
pub fn quick_check<R: Read + Seek>(
    reader: R,
    len: u64,
    lim: &ContainerLimits,
    bud: &Budget,
) -> Result<ContainerKind, ProbeError> {
    let mut rd = Rd {
        f: BufReader::with_capacity(16 * 1024, reader),
        len,
        bud,
    };
    let mut magic = [0u8; 12];
    let got = rd.read_at(0, &mut magic)?;
    if got < 12 {
        return Err(ProbeError::Damaged(
            "file too short to be a media container".into(),
        ));
    }
    if magic[..4] == MKV_MAGIC {
        rd.seek(0)?;
        let mut top = 0u32;
        let seg_end = loop {
            top += 1;
            if top > lim.max_top_level {
                return Err(ProbeError::LimitExceeded(
                    "too many top-level Matroska elements".into(),
                ));
            }
            let e = rd.elem().map_err(|x| match x {
                ProbeError::Damaged(_) => {
                    ProbeError::Damaged("unreadable top-level element".into())
                }
                o => o,
            })?;
            if e.id == ID_SEGMENT {
                break e.end(len);
            }
            let sz = e.size.ok_or_else(|| {
                ProbeError::Damaged("unknown-size element before the Segment".into())
            })?;
            if e.start.saturating_add(sz) > len {
                return Err(ProbeError::Damaged(
                    "element beyond the end of the file".into(),
                ));
            }
            rd.seek(e.start + sz)?;
        };
        let mut seen = 0;
        while rd.pos()? < seg_end && seen < 64 {
            seen += 1;
            let e = rd
                .elem()
                .map_err(|_| ProbeError::Damaged("unreadable level-1 element".into()))?;
            match e.id {
                ID_TRACKS => return Ok(ContainerKind::Matroska),
                ID_CLUSTER => break,
                _ => {}
            }
            let Some(sz) = e.size else { break };
            if e.start.saturating_add(sz) > len {
                break;
            }
            rd.seek(e.start + sz)?;
        }
        return Err(ProbeError::Damaged(
            "no Tracks element before the first Cluster".into(),
        ));
    }
    if &magic[4..8] == b"ftyp" {
        find_moov(&mut rd, lim)?;
        return Ok(ContainerKind::Mp4);
    }
    Err(ProbeError::NotSupported(
        "not an MP4/MOV or Matroska/WebM file".into(),
    ))
}
