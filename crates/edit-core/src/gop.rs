//! Proof that EVERY random-access point of an MP4 video track is a safe, independent start for a decoder (Task 021, L-146). Safe code only.
//!
//! Why this exists. The seek path used to skip its 2.5 s "step back" when the sample table had no composition offsets (`ctts`), and the editor used the
//! container's key-frame flag. Neither is a proof: a stream without `ctts` has no reordering, but its sync samples can still be non-IDR I pictures (or
//! P pictures after intra refresh) whose following pictures reference pictures from BEFORE the sync sample; starting the decoder there shows damaged or
//! wrong frames. A safe start is an IDR access unit (all reference state is reset) with no leading pictures. This module checks exactly that, on the
//! samples themselves:
//!
//! * the video sample entry is AVC (`avc1` / `avc3` with an `avcC` box) and the file is NOT fragmented (a fragmented file keeps its samples in `moof`/`trun`,
//!   which this reader does not read, so nothing can be said about it);
//! * the sample table lists sync samples (`stss`), the first sample is one of them, and there are at most [`MAX_SYNC_SAMPLES`];
//! * the first VCL NAL unit of EVERY sync sample is an IDR slice (type 5) — SPS/PPS/SEI/AUD units before it are skipped, anything else is not proven;
//! * for EVERY sync sample all earlier-decoded samples are presented before it and all later-decoded ones after it (no leading pictures, no open GOP);
//! * every table is consistent (sample counts agree, offsets inside the file).
//!
//! Anything that cannot be established is [`AccessProof::NotProven`] and the caller keeps its conservative path. The proof reads a few hundred bytes per sync
//! sample (a bounded number of small reads), never decodes a picture, never writes, and honours a cancel flag. It does not prove that Media Foundation lands
//! on a sync sample — that is an assumption about the platform decoder, covered by the PLY-03R seek-accuracy scenario.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}
fn be64(b: &[u8]) -> u64 {
    u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}
/// The boxes of `buf` as `(type, payload)`; a malformed size ends the iteration (never panics).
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
        // checked: a hostile 64-bit size must not wrap around (it would make the slice below invalid or the loop endless)
        let Some(end) = (p as u64).checked_add(size) else {
            break;
        };
        if size < head as u64 || end > buf.len() as u64 {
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

/// Largest number of samples of the video track that are tabulated (memory bound, about 9 h at 60 fps).
pub const MAX_SAMPLES: usize = 2_000_000;
/// Largest number of sync samples that are read (I/O bound, about 11 h at one IDR per 2 s).
pub const MAX_SYNC_SAMPLES: usize = 20_000;
/// Largest `moov` box read into memory.
const MAX_MOOV_BYTES: u64 = 256 * 1024 * 1024;
const FIRST_WINDOW: usize = 512;
const SECOND_WINDOW: usize = 8192;

/// Why a stream could not be proven safe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotProven {
    /// Not an ISO BMFF file.
    NotMp4,
    /// No usable `moov` box.
    NoMoov,
    /// Fragmented MP4 (`mvex` / `moof`): the samples are not in the sample table.
    Fragmented,
    /// No video track.
    NoVideoTrack,
    /// The video sample entry is neither AVC with an `avcC` box nor HEVC with an `hvcC` box (other codecs are not proven here).
    UnsupportedCodec,
    /// No sync sample table (every sample may be a random-access candidate; nothing is claimed).
    NoSyncTable,
    /// The first sample is not a sync sample.
    FirstSampleNotSync,
    /// More samples or sync samples than the bounds allow.
    TooLarge,
    /// A file operation failed or a sample lies outside the file.
    Unreadable(String),
    /// A table is missing, inconsistent or of an unsupported kind.
    Malformed(&'static str),
    /// The sync sample (1-based) does not start with an IDR slice.
    NonIdrSync {
        /// 1-based sample number.
        sample: u32,
    },
    /// The sync sample (1-based) has leading pictures (open GOP) or is not a split point of the presentation order.
    LeadingPictures {
        /// 1-based sample number.
        sample: u32,
    },
    /// The proof was cancelled.
    Cancelled,
}

/// Result of [`prove_access_points`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessProof {
    /// Every sync sample starts with an IDR slice and has no leading pictures.
    ClosedIdr {
        /// Samples of the video track.
        samples: u32,
        /// Sync samples checked.
        sync: u32,
    },
    /// Nothing is claimed.
    NotProven(NotProven),
}

impl AccessProof {
    /// True when the stream is proven to be safe to start decoding at any of its sync samples.
    #[must_use]
    pub fn is_proven(&self) -> bool {
        matches!(self, AccessProof::ClosedIdr { .. })
    }
}

/// Why one sync sample is not a safe start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncFault {
    /// Pictures decoded after it are presented before it (open GOP), or an earlier-decoded picture is presented after it.
    LeadingPictures,
    /// The first slice of the access unit is not an IDR slice (non-IDR I picture, recovery point, intra refresh): later pictures may reference earlier ones.
    NonIdr,
}

/// What the samples of the first video track say about every one of its sync samples (no early exit): the shared description used by the player, the
/// editor and the smart-rendering lab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessMap {
    /// Samples of the video track.
    pub samples: u32,
    /// Number of sync samples read.
    pub sync: u32,
    /// Sync samples (1-based sample numbers, ascending) that are NOT safe starts, with the reason.
    pub faults: Vec<(u32, SyncFault)>,
    /// Non-IDR sync samples whose recovery point SEI asks for `recovery_frame_cnt > 0` frames before the picture is complete (gradual decoding refresh,
    /// "intra refresh"): (1-based sample number, recovery_frame_cnt). Task 022 (L-150): a decoder started there outputs unfinished pictures.
    pub gradual: Vec<(u32, u32)>,
}

/// How an EXACT (frame-accurate) seek may be served for a stream (Task 022, L-150). Decided from the samples, never from a name or a guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExactSeekClass {
    /// Nothing special is known: the player's usual positioning (with its preroll, or none when the access points are proven).
    Standard,
    /// Gradual-refresh stream whose first sample is an IDR: Media Foundation does not honour the recovery point (it delivers unfinished pictures after
    /// a seek), so an exact seek is served ONLY by decoding sequentially from the start of the stream, and only within a bounded distance.
    SequentialFromStart,
    /// Gradual-refresh stream that does not start with an IDR: there is no safe anchor; exact seeks are refused (nothing wrong is shown as exact).
    Unavailable,
}

impl AccessMap {
    /// The exact-seek class of the stream (see [`ExactSeekClass`]).
    #[must_use]
    pub fn exact_seek_class(&self) -> ExactSeekClass {
        if self.gradual.is_empty() {
            ExactSeekClass::Standard
        } else if self
            .faults
            .first()
            .is_some_and(|&(n, f)| n == 1 && f == SyncFault::NonIdr)
        {
            ExactSeekClass::Unavailable
        } else {
            ExactSeekClass::SequentialFromStart
        }
    }
}

impl AccessMap {
    /// True when sample `decode_index` (0-based, decode order) is a sync sample that is not a safe start.
    #[must_use]
    pub fn is_unsafe(&self, decode_index: usize) -> bool {
        u32::try_from(decode_index + 1)
            .is_ok_and(|n| self.faults.binary_search_by_key(&n, |f| f.0).is_ok())
    }

    /// True when every sync sample is a safe start.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.faults.is_empty()
    }
}

/// Reads the access map of the first video track of the MP4 at `path` (see the module documentation). Runs on the calling thread; call it off the UI
/// thread. `cancel` is polled between reads.
pub fn scan_access_points(path: &Path, cancel: &AtomicBool) -> Result<AccessMap, NotProven> {
    scan(path, cancel)
}

/// Proves (or declines to prove) that every sync sample of the first video track of the MP4 at `path` is an IDR start without leading pictures.
/// Runs on the calling thread; call it off the UI thread. `cancel` is polled between reads.
pub fn prove_access_points(path: &Path, cancel: &AtomicBool) -> AccessProof {
    access_report(path, cancel).0
}

/// The proof of [`prove_access_points`] and the exact-seek class of the same scan (one read of the sample tables). A stream that cannot be read or is not
/// an MP4/AVC stream is `Standard` (nothing is claimed, the player's usual behaviour stays).
pub fn access_report(path: &Path, cancel: &AtomicBool) -> (AccessProof, ExactSeekClass) {
    let scanned = scan(path, cancel);
    let class = scanned
        .as_ref()
        .map_or(ExactSeekClass::Standard, AccessMap::exact_seek_class);
    let proof = match scanned {
        Ok(m) => match m.faults.first() {
            None => AccessProof::ClosedIdr {
                samples: m.samples,
                sync: m.sync,
            },
            Some(&(sample, SyncFault::NonIdr)) => {
                AccessProof::NotProven(NotProven::NonIdrSync { sample })
            }
            Some(&(sample, SyncFault::LeadingPictures)) => {
                AccessProof::NotProven(NotProven::LeadingPictures { sample })
            }
        },
        Err(e) => AccessProof::NotProven(e),
    };
    (proof, class)
}

fn io<T>(r: std::io::Result<T>) -> Result<T, NotProven> {
    r.map_err(|e| NotProven::Unreadable(e.to_string()))
}

fn read_moov(f: &mut File, len: u64) -> Result<Vec<u8>, NotProven> {
    let mut pos = 0u64;
    let mut first = true;
    while pos + 8 <= len {
        io(f.seek(SeekFrom::Start(pos)))?;
        let mut h = [0u8; 16];
        let got = io(f.read(&mut h))?;
        if got < 8 {
            break;
        }
        if first {
            if &h[4..8] != b"ftyp" {
                return Err(NotProven::NotMp4);
            }
            first = false;
        }
        let mut size = u64::from(be32(&h));
        let mut head = 8u64;
        if size == 1 && got >= 16 {
            size = be64(&h[8..]);
            head = 16;
        } else if size == 0 {
            size = len - pos;
        }
        let Some(end) = pos.checked_add(size) else {
            break;
        };
        if size < head || end > len {
            break;
        }
        if &h[4..8] == b"moof" {
            return Err(NotProven::Fragmented);
        }
        if &h[4..8] == b"moov" {
            let payload = size - head;
            if payload > MAX_MOOV_BYTES {
                return Err(NotProven::TooLarge);
            }
            io(f.seek(SeekFrom::Start(pos + head)))?;
            let mut buf = vec![0u8; payload as usize];
            io(f.read_exact(&mut buf))?;
            return Ok(buf);
        }
        pos = end;
    }
    if first {
        Err(NotProven::NotMp4)
    } else {
        Err(NotProven::NoMoov)
    }
}

fn full_box_entries(
    b: &[u8],
    entry: usize,
    what: &'static str,
) -> Result<(usize, usize), NotProven> {
    // (count, start of the entries) of a version/flags + count table
    if b.len() < 8 {
        return Err(NotProven::Malformed(what));
    }
    let n = be32(&b[4..]) as usize;
    if n > MAX_SAMPLES.max(MAX_SYNC_SAMPLES) * 2 || 8 + n * entry > b.len() {
        return Err(NotProven::Malformed(what));
    }
    Ok((n, 8))
}

fn scan(path: &Path, cancel: &AtomicBool) -> Result<AccessMap, NotProven> {
    let mut f = io(File::open(path))?;
    let len = io(f.metadata())?.len();
    let moov = read_moov(&mut f, len)?;
    if find(&moov, b"mvex").is_some() {
        return Err(NotProven::Fragmented);
    }
    // the first video track
    let stbl = boxes(&moov)
        .into_iter()
        .filter(|(t, _)| t == b"trak")
        .find_map(|(_, trak)| {
            let mdia = find(trak, b"mdia")?;
            let hdlr = find(mdia, b"hdlr")?;
            (hdlr.len() >= 12 && &hdlr[8..12] == b"vide")
                .then(|| find(mdia, b"minf").and_then(|m| find(m, b"stbl")))
                .flatten()
        })
        .ok_or(NotProven::NoVideoTrack)?;

    // codec: AVC with avcC or HEVC with hvcC, and the NAL length size
    let stsd = find(stbl, b"stsd").ok_or(NotProven::UnsupportedCodec)?;
    if stsd.len() < 8 + 8 {
        return Err(NotProven::UnsupportedCodec);
    }
    // exactly ONE sample entry: with several, the sample-to-entry mapping would decide the codec per sample, which this proof does not follow
    if be32(&stsd[4..]) != 1 {
        return Err(NotProven::Malformed("several sample entries"));
    }
    let entry_size = be32(&stsd[8..]) as usize;
    let entry = stsd[8..]
        .get(..entry_size)
        .ok_or(NotProven::Malformed("sample entry size"))?;
    if entry.len() < 8 {
        return Err(NotProven::UnsupportedCodec);
    }
    let (codec, lsize) = match &entry[4..8] {
        b"avc1" | b"avc3" => {
            let at = entry
                .windows(4)
                .position(|w| w == b"avcC")
                .ok_or(NotProven::UnsupportedCodec)?;
            let avcc = &entry[at + 4..];
            if avcc.len() < 5 || avcc[0] != 1 {
                return Err(NotProven::UnsupportedCodec);
            }
            (Codec::Avc, usize::from(avcc[4] & 3) + 1)
        }
        b"hvc1" | b"hev1" => {
            let at = entry
                .windows(4)
                .position(|w| w == b"hvcC")
                .ok_or(NotProven::UnsupportedCodec)?;
            let hvcc = &entry[at + 4..];
            // HEVCDecoderConfigurationRecord: version 1, lengthSizeMinusOne in the low two bits of byte 21
            if hvcc.len() < 23 || hvcc[0] != 1 {
                return Err(NotProven::UnsupportedCodec);
            }
            (Codec::Hevc, usize::from(hvcc[21] & 3) + 1)
        }
        _ => return Err(NotProven::UnsupportedCodec),
    };
    if lsize == 3 {
        return Err(NotProven::Malformed("NAL length size 3"));
    }

    // sizes
    let stsz = find(stbl, b"stsz").ok_or(NotProven::Malformed("stsz missing"))?;
    if stsz.len() < 12 {
        return Err(NotProven::Malformed("stsz"));
    }
    let constant = be32(&stsz[4..]);
    let n = be32(&stsz[8..]) as usize;
    if n == 0 {
        return Err(NotProven::NoSyncTable);
    }
    if n > MAX_SAMPLES {
        return Err(NotProven::TooLarge);
    }
    let mut prefix = Vec::with_capacity(n + 1);
    prefix.push(0u64);
    for i in 0..n {
        let s = if constant != 0 {
            constant
        } else {
            let at = 12 + i * 4;
            if at + 4 > stsz.len() {
                return Err(NotProven::Malformed("stsz entries"));
            }
            be32(&stsz[at..])
        };
        let last = *prefix.last().unwrap_or(&0);
        prefix.push(last + u64::from(s));
    }
    let size_of = |i: usize| prefix[i + 1] - prefix[i];

    // time stamps: decode time from stts, presentation time = decode time + ctts offset
    let stts = find(stbl, b"stts").ok_or(NotProven::Malformed("stts missing"))?;
    let (nstts, o) = full_box_entries(stts, 8, "stts")?;
    let mut dts = Vec::with_capacity(n);
    let mut t = 0i64;
    for e in 0..nstts {
        let count = be32(&stts[o + e * 8..]) as usize;
        let delta = i64::from(be32(&stts[o + e * 8 + 4..]));
        for _ in 0..count {
            if dts.len() >= n {
                break;
            }
            dts.push(t);
            t += delta;
        }
    }
    if dts.len() != n {
        return Err(NotProven::Malformed("stts does not cover every sample"));
    }
    let mut pts = dts.clone();
    if let Some(ctts) = find(stbl, b"ctts") {
        let version = ctts.first().copied().unwrap_or(0);
        let (nc, o) = full_box_entries(ctts, 8, "ctts")?;
        let mut i = 0usize;
        for e in 0..nc {
            let count = be32(&ctts[o + e * 8..]) as usize;
            let raw = be32(&ctts[o + e * 8 + 4..]);
            let off = if version == 1 {
                i64::from(raw as i32)
            } else {
                i64::from(raw)
            };
            for _ in 0..count {
                if i >= n {
                    break;
                }
                pts[i] += off;
                i += 1;
            }
        }
        if i != n {
            return Err(NotProven::Malformed("ctts does not cover every sample"));
        }
    }

    // sync samples
    let stss = find(stbl, b"stss").ok_or(NotProven::NoSyncTable)?;
    let (nsync, o) = full_box_entries(stss, 4, "stss")?;
    if nsync == 0 {
        return Err(NotProven::NoSyncTable);
    }
    if nsync > MAX_SYNC_SAMPLES {
        return Err(NotProven::TooLarge);
    }
    let sync: Vec<usize> = (0..nsync)
        .map(|e| be32(&stss[o + e * 4..]) as usize)
        .collect();
    if sync[0] != 1 {
        return Err(NotProven::FirstSampleNotSync);
    }
    if sync.windows(2).any(|w| w[0] >= w[1]) || *sync.last().unwrap_or(&0) > n {
        return Err(NotProven::Malformed(
            "stss not ascending or beyond the samples",
        ));
    }

    // chunk layout
    let stsc = find(stbl, b"stsc").ok_or(NotProven::Malformed("stsc missing"))?;
    let (nsc, o) = full_box_entries(stsc, 12, "stsc")?;
    let (chunk_off, wide) = if let Some(co) = find(stbl, b"co64") {
        (co, true)
    } else {
        (
            find(stbl, b"stco").ok_or(NotProven::Malformed("stco missing"))?,
            false,
        )
    };
    let (nchunks, co) = full_box_entries(chunk_off, if wide { 8 } else { 4 }, "stco")?;
    let runs: Vec<(usize, usize)> = (0..nsc)
        .map(|e| {
            (
                be32(&stsc[o + e * 12..]) as usize,
                be32(&stsc[o + e * 12 + 4..]) as usize,
            )
        })
        .collect();
    if runs.is_empty() || runs[0].0 != 1 || runs.windows(2).any(|w| w[0].0 >= w[1].0) {
        return Err(NotProven::Malformed("stsc"));
    }
    let mut chunk_first = Vec::with_capacity(nchunks);
    let mut next = 0usize;
    let mut run = 0usize;
    for c in 1..=nchunks {
        while run + 1 < runs.len() && runs[run + 1].0 <= c {
            run += 1;
        }
        chunk_first.push(next);
        next += runs[run].1;
        if next > n {
            return Err(NotProven::Malformed("stsc covers more samples than stsz"));
        }
    }
    if next != n {
        return Err(NotProven::Malformed("stsc does not cover every sample"));
    }
    let offset_of = |s: usize| -> Option<u64> {
        let c = chunk_first.partition_point(|&f| f <= s).checked_sub(1)?;
        let base = if wide {
            be64(&chunk_off[co + c * 8..])
        } else {
            u64::from(be32(&chunk_off[co + c * 4..]))
        };
        base.checked_add(prefix[s] - prefix[chunk_first[c]])
    };

    // presentation-order bounds for the leading-picture test
    let mut prefix_max = Vec::with_capacity(n);
    let mut m = i64::MIN;
    for &p in &pts {
        m = m.max(p);
        prefix_max.push(m);
    }
    let mut suffix_min = vec![i64::MAX; n + 1];
    for i in (0..n).rev() {
        suffix_min[i] = suffix_min[i + 1].min(pts[i]);
    }

    let mut faults = Vec::new();
    let mut gradual = Vec::new();
    for (k, &num) in sync.iter().enumerate() {
        if k % 64 == 0 && cancel.load(Ordering::Relaxed) {
            return Err(NotProven::Cancelled);
        }
        let s = num - 1;
        let split = s == 0 || prefix_max[s - 1] < suffix_min[s];
        if !split || pts[s] > suffix_min[s + 1] {
            faults.push((num as u32, SyncFault::LeadingPictures));
            continue;
        }
        let off = offset_of(s).ok_or(NotProven::Malformed("chunk of a sync sample"))?;
        let size = size_of(s);
        if off.checked_add(size).is_none_or(|e| e > len) {
            return Err(NotProven::Unreadable(format!(
                "sample {num} lies outside the file"
            )));
        }
        let (nal, recovery) = first_vcl_type(&mut f, off, size as usize, lsize, codec)?;
        if !codec.is_idr(nal) {
            faults.push((num as u32, SyncFault::NonIdr));
            if let Some(cnt) = recovery.filter(|&c| c > 0) {
                gradual.push((num as u32, cnt));
            }
        }
    }
    Ok(AccessMap {
        samples: n as u32,
        sync: nsync as u32,
        faults,
        gradual,
    })
}

/// NAL unit type of the first slice (VCL) unit of the sample at `off` (skipping parameter sets, SEI, AUD and similar non-VCL units) and the
/// `recovery_frame_cnt` of a recovery point SEI that precedes it, if any.
fn first_vcl_type(
    f: &mut File,
    off: u64,
    size: usize,
    lsize: usize,
    codec: Codec,
) -> Result<(u8, Option<u32>), NotProven> {
    for window in [FIRST_WINDOW, SECOND_WINDOW] {
        let want = size.min(window);
        let mut buf = vec![0u8; want];
        io(f.seek(SeekFrom::Start(off)))?;
        io(f.read_exact(&mut buf))?;
        match scan_nals(&buf, size, lsize, codec) {
            Scan::Found(t, r) => return Ok((t, r)),
            Scan::Bad => return Err(NotProven::Malformed("NAL units of a sync sample")),
            Scan::NeedMore if want >= size => {
                return Err(NotProven::Malformed("sample ends before a slice"));
            }
            Scan::NeedMore => {}
        }
    }
    Err(NotProven::Malformed(
        "no slice within the first 8 KiB of a sync sample",
    ))
}

enum Scan {
    Found(u8, Option<u32>),
    NeedMore,
    Bad,
}

/// `recovery_frame_cnt` of the first recovery point message (payload type 6) of an SEI NAL unit payload (the bytes after the NAL header), if any.
/// Emulation-prevention bytes are removed first; a malformed message ends the search (`None`, never a guess).
fn sei_recovery_frame_cnt(nal_payload: &[u8], signed: bool) -> Option<u32> {
    let mut rbsp = Vec::with_capacity(nal_payload.len().min(64));
    let mut zeros = 0u32;
    for &b in nal_payload.iter().take(256) {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        rbsp.push(b);
    }
    let mut p = 0usize;
    while p + 2 <= rbsp.len() {
        let mut t = 0usize;
        while *rbsp.get(p)? == 0xFF {
            t += 255;
            p += 1;
        }
        t += usize::from(*rbsp.get(p)?);
        p += 1;
        let mut sz = 0usize;
        while *rbsp.get(p)? == 0xFF {
            sz += 255;
            p += 1;
        }
        sz += usize::from(*rbsp.get(p)?);
        p += 1;
        if t == 6 {
            // recovery_frame_cnt is ue(v): leading zero bits, a one, then as many bits
            let mut bit = 0usize;
            let get = |i: usize| rbsp.get(p + i / 8).map(|b| (b >> (7 - i % 8)) & 1);
            let mut lz = 0usize;
            while get(bit)? == 0 {
                lz += 1;
                bit += 1;
                if lz > 16 {
                    return None;
                }
            }
            bit += 1;
            let mut v = 0u32;
            for _ in 0..lz {
                v = (v << 1) | u32::from(get(bit)?);
                bit += 1;
            }
            let code = (1u32 << lz) - 1 + v;
            // se(v) (HEVC): codeNum k maps to +(k+1)/2 for odd k and -(k/2) for even k; only a positive value means pictures still to be decoded
            return Some(if signed {
                u32::from(code % 2 == 1) * code.div_ceil(2)
            } else {
                code
            });
        }
        p += sz;
    }
    None
}

/// The codec of the video sample entry (the two the proof understands).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Codec {
    Avc,
    Hevc,
}

impl Codec {
    /// True when `nal` (the type of the first slice NAL unit of a sync sample) is a clean decoder refresh: AVC IDR (5); HEVC IDR_W_RADL (19) or IDR_N_LP (20).
    /// HEVC CRA (21) and BLA (16..=18) are random access points too, but a CRA may have RASL/RADL leading pictures (open GOP) and no stream-level flag
    /// says otherwise, so they are NOT claimed as safe starts here (the editor and the player then decode from an earlier IDR or refuse).
    fn is_idr(self, nal: u8) -> bool {
        match self {
            Codec::Avc => nal == 5,
            Codec::Hevc => nal == 19 || nal == 20,
        }
    }
}

fn scan_nals(buf: &[u8], size: usize, lsize: usize, codec: Codec) -> Scan {
    let mut pos = 0usize;
    let mut recovery = None;
    loop {
        let hdr_len = if codec == Codec::Hevc { 2 } else { 1 };
        if pos + lsize + hdr_len > buf.len() {
            return Scan::NeedMore;
        }
        let len = buf[pos..pos + lsize]
            .iter()
            .fold(0usize, |a, &b| (a << 8) | usize::from(b));
        let hdr = buf[pos + lsize];
        if len < hdr_len || hdr & 0x80 != 0 || pos + lsize + len > size {
            return Scan::Bad;
        }
        if codec == Codec::Hevc {
            // nal_unit_header: forbidden_zero(1) type(6) layer_id(6) temporal_id_plus1(3); only the base layer is understood
            let typ = (hdr >> 1) & 0x3F;
            let layer = ((hdr & 1) << 5) | (buf[pos + lsize + 1] >> 3);
            if layer != 0 || buf[pos + lsize + 1] & 7 == 0 {
                return Scan::Bad;
            }
            match typ {
                0..=31 => return Scan::Found(typ, recovery),
                32..=40 => {
                    if typ == 39 && recovery.is_none() {
                        // prefix SEI: the recovery point message is payload type 6 as in AVC, but recovery_poc_cnt is se(v) (positive = pictures to wait)
                        let end = (pos + lsize + len).min(buf.len());
                        recovery = sei_recovery_frame_cnt(&buf[pos + lsize + 2..end], true);
                    }
                    pos += lsize + len;
                    continue;
                }
                _ => return Scan::Bad,
            }
        }
        match hdr & 0x1F {
            1..=5 => return Scan::Found(hdr & 0x1F, recovery),
            6..=15 | 19 => {
                if hdr & 0x1F == 6 && recovery.is_none() {
                    let end = (pos + lsize + len).min(buf.len());
                    recovery = sei_recovery_frame_cnt(&buf[pos + lsize + 1..end], false);
                }
                pos += lsize + len;
            }
            _ => return Scan::Bad,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn mk_box(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(typ);
        v.extend_from_slice(payload);
        v
    }
    fn table(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut v = vec![0, 0, 0, 0];
        v.extend((entries.len() as u32).to_be_bytes());
        for e in entries {
            v.extend_from_slice(e);
        }
        v
    }
    fn u32s(vals: &[u32]) -> Vec<u8> {
        vals.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    const IDR: [u8; 6] = [0, 0, 0, 2, 0x65, 0x88];
    const P: [u8; 6] = [0, 0, 0, 2, 0x41, 0x9A];
    const NON_IDR_I: [u8; 6] = [0, 0, 0, 2, 0x61, 0x88];
    /// SPS + PPS + SEI + IDR slice (parameter sets in band, as `avc3` and some encoders write them)
    fn with_headers_idr() -> Vec<u8> {
        let mut v = vec![
            0, 0, 0, 3, 0x67, 1, 2, 0, 0, 0, 2, 0x68, 3, 0, 0, 0, 3, 0x06, 5, 0x80,
        ];
        v.extend_from_slice(&IDR);
        v
    }

    struct Spec {
        samples: Vec<Vec<u8>>,
        sync: Vec<u32>,
        /// presentation time of each sample in decode order (ticks of 1); `None` = no ctts box (pts = dts)
        pts: Option<Vec<i64>>,
        codec: &'static [u8; 4],
        /// write an `hvcC` (HEVC) configuration box instead of `avcC`
        hevc: bool,
        fragmented: bool,
        truncate_mdat: usize,
        /// `lengthSizeMinusOne` written to the `hvcC` box (3 = 4-byte NAL lengths)
        length_size_minus_one: u8,
    }
    impl Spec {
        fn plain(samples: Vec<Vec<u8>>, sync: Vec<u32>) -> Self {
            Spec {
                samples,
                sync,
                pts: None,
                codec: b"avc1",
                hevc: false,
                fragmented: false,
                truncate_mdat: 0,
                length_size_minus_one: 3,
            }
        }
    }

    fn build(spec: &Spec) -> Vec<u8> {
        let ftyp = mk_box(b"ftyp", b"isom\0\0\0\0isom");
        let mdat_payload: Vec<u8> = spec.samples.concat();
        let mdat_off = (ftyp.len() + 8) as u32;
        let avcc = [1u8, 66, 0, 30, 0xFF, 0xE0, 0, 0];
        let mut hvcc = [0u8; 23];
        hvcc[0] = 1;
        hvcc[21] = spec.length_size_minus_one; // 3 = 4-byte NAL lengths
        let mut entry = vec![0u8; 78];
        if spec.hevc {
            entry.extend(mk_box(b"hvcC", &hvcc));
        } else {
            entry.extend(mk_box(b"avcC", &avcc));
        }
        let mut e = ((entry.len() + 8) as u32).to_be_bytes().to_vec();
        e.extend_from_slice(spec.codec);
        e.extend(entry);
        let stsd = mk_box(b"stsd", &table(&[e]));
        let n = spec.samples.len() as u32;
        let stts = mk_box(b"stts", &table(&[u32s(&[n, 1])]));
        let sizes: Vec<u32> = spec.samples.iter().map(|s| s.len() as u32).collect();
        let mut stsz = vec![0, 0, 0, 0, 0, 0, 0, 0];
        stsz.extend(n.to_be_bytes());
        stsz.extend(u32s(&sizes));
        let stsc = mk_box(b"stsc", &table(&[u32s(&[1, n, 1])]));
        let stco = mk_box(b"stco", &table(&[u32s(&[mdat_off])]));
        let stss = mk_box(
            b"stss",
            &table(
                &spec
                    .sync
                    .iter()
                    .map(|s| s.to_be_bytes().to_vec())
                    .collect::<Vec<_>>(),
            ),
        );
        let mut stbl_p = [stsd, stts].concat();
        if let Some(p) = &spec.pts {
            let entries: Vec<Vec<u8>> = p
                .iter()
                .enumerate()
                .map(|(i, &v)| u32s(&[1, (v - i as i64 + 2) as u32]))
                .collect();
            stbl_p.extend(mk_box(b"ctts", &table(&entries)));
        }
        stbl_p.extend(stss);
        stbl_p.extend(mk_box(b"stsz", &stsz));
        stbl_p.extend(stsc);
        stbl_p.extend(stco);
        let mut hdlr = vec![0u8; 8];
        hdlr.extend_from_slice(b"vide");
        hdlr.extend_from_slice(&[0u8; 12]);
        let minf = mk_box(b"minf", &mk_box(b"stbl", &stbl_p));
        let mdia = mk_box(b"mdia", &[mk_box(b"hdlr", &hdlr), minf].concat());
        let mut moov_p = mk_box(b"trak", &mdia);
        if spec.fragmented {
            moov_p.extend(mk_box(b"mvex", &[]));
        }
        let mut out = ftyp;
        let mdat = mk_box(b"mdat", &mdat_payload);
        out.extend(mdat);
        out.extend(mk_box(b"moov", &moov_p));
        if spec.truncate_mdat > 0 {
            // simulate a sample that lies beyond the end of the file by cutting the tail of the file (moov first, so rebuild with a lie in stco)
            let cut = out.len() - spec.truncate_mdat;
            out.truncate(cut);
        }
        out
    }

    fn prove_bytes(tag: &str, spec: &Spec) -> AccessProof {
        let dir = std::env::temp_dir().join(format!("mf-gop-test-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.mp4");
        std::fs::File::create(&p)
            .unwrap()
            .write_all(&build(spec))
            .unwrap();
        let r = prove_access_points(&p, &AtomicBool::new(false));
        let _ = std::fs::remove_dir_all(&dir);
        r
    }

    #[test]
    fn idr_only_sync_samples_without_reordering_are_proven() {
        let spec = Spec::plain(
            vec![
                IDR.to_vec(),
                P.to_vec(),
                P.to_vec(),
                IDR.to_vec(),
                P.to_vec(),
            ],
            vec![1, 4],
        );
        assert_eq!(
            prove_bytes("ok", &spec),
            AccessProof::ClosedIdr {
                samples: 5,
                sync: 2
            }
        );
    }

    #[test]
    fn parameter_sets_and_sei_before_the_slice_are_skipped() {
        let spec = Spec::plain(
            vec![with_headers_idr(), P.to_vec(), with_headers_idr()],
            vec![1, 3],
        );
        assert!(prove_bytes("hdr", &spec).is_proven());
    }

    /// L-146 reproduced: no `ctts` (the old "proof") but the second sync sample is a non-IDR I picture, so the later P pictures may reference pictures
    /// from before it. The container flag and the missing `ctts` both look fine; the NAL type does not.
    #[test]
    fn a_non_idr_sync_sample_without_ctts_is_not_proven() {
        let spec = Spec::plain(
            vec![IDR.to_vec(), P.to_vec(), NON_IDR_I.to_vec(), P.to_vec()],
            vec![1, 3],
        );
        assert_eq!(
            prove_bytes("nonidr", &spec),
            AccessProof::NotProven(NotProven::NonIdrSync { sample: 3 })
        );
    }

    /// SEI with a recovery point message (payload type 6) followed by a non-IDR slice: `recovery_frame_cnt` = 59 (ue(v) = 00000 111100), exact match 1.
    fn gradual_59() -> Vec<u8> {
        let mut v = vec![0, 0, 0, 6, 0x06, 0x06, 0x02, 0x07, 0x90, 0x80];
        v.extend_from_slice(&NON_IDR_I);
        v
    }
    /// Same message with `recovery_frame_cnt` = 0 (ue(v) = 1): the picture itself is a clean random-access point.
    fn recovery_0() -> Vec<u8> {
        let mut v = vec![0, 0, 0, 5, 0x06, 0x06, 0x01, 0xC0, 0x80];
        v.extend_from_slice(&NON_IDR_I);
        v
    }
    fn class_bytes(tag: &str, spec: &Spec) -> (AccessProof, ExactSeekClass) {
        let dir = std::env::temp_dir().join(format!("mf-gop-test-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.mp4");
        std::fs::File::create(&p)
            .unwrap()
            .write_all(&build(spec))
            .unwrap();
        let r = access_report(&p, &AtomicBool::new(false));
        let _ = std::fs::remove_dir_all(&dir);
        r
    }

    /// L-150 (Task 022): a recovery point with `recovery_frame_cnt` > 0 (intra refresh) is recognised from the SEI and classified; the stream is still NOT
    /// proven, and an IDR first sample gives the sequential-from-start class.
    #[test]
    fn a_gradual_refresh_recovery_point_is_recognised() {
        let spec = Spec::plain(
            vec![IDR.to_vec(), P.to_vec(), gradual_59(), P.to_vec()],
            vec![1, 3],
        );
        let (proof, class) = class_bytes("gradual", &spec);
        assert_eq!(
            proof,
            AccessProof::NotProven(NotProven::NonIdrSync { sample: 3 })
        );
        assert_eq!(class, ExactSeekClass::SequentialFromStart);
    }

    /// A recovery point with `recovery_frame_cnt` = 0 and a plain non-IDR I picture are not gradual refresh: the usual positioning stays (no regression
    /// for the streams that PLY-03R measured).
    #[test]
    fn a_zero_count_recovery_point_and_a_plain_non_idr_i_are_not_gradual() {
        let a = Spec::plain(
            vec![IDR.to_vec(), P.to_vec(), recovery_0(), P.to_vec()],
            vec![1, 3],
        );
        assert_eq!(class_bytes("rec0", &a).1, ExactSeekClass::Standard);
        let b = Spec::plain(
            vec![IDR.to_vec(), P.to_vec(), NON_IDR_I.to_vec(), P.to_vec()],
            vec![1, 3],
        );
        assert_eq!(class_bytes("plainI", &b).1, ExactSeekClass::Standard);
    }

    /// Gradual refresh from the very first sample: there is no IDR anchor, exact seeks are unavailable.
    #[test]
    fn gradual_refresh_without_a_leading_idr_has_no_anchor() {
        let spec = Spec::plain(
            vec![gradual_59(), P.to_vec(), gradual_59(), P.to_vec()],
            vec![1, 3],
        );
        assert_eq!(
            class_bytes("noanchor", &spec).1,
            ExactSeekClass::Unavailable
        );
    }

    #[test]
    fn sei_recovery_parser_reads_counts_and_ignores_other_messages() {
        // user_data_unregistered (type 5, size 2) before the recovery point message
        assert_eq!(
            sei_recovery_frame_cnt(
                &[0x05, 0x02, 0xAA, 0xBB, 0x06, 0x02, 0x07, 0x90, 0x80],
                false
            ),
            Some(59)
        );
        assert_eq!(
            sei_recovery_frame_cnt(&[0x06, 0x01, 0xC0, 0x80], false),
            Some(0)
        );
        assert_eq!(
            sei_recovery_frame_cnt(&[0x05, 0x01, 0xAA, 0x80], false),
            None
        );
        assert_eq!(sei_recovery_frame_cnt(&[], false), None);
        assert_eq!(sei_recovery_frame_cnt(&[0x06], false), None);
    }

    #[test]
    fn closed_gop_with_b_frames_is_proven_and_open_gop_is_not() {
        // decode order I0 P3 B1 B2 | I4 P7 B5 B6 : closed (leading pictures of the second I do not exist)
        let closed = Spec {
            pts: Some(vec![0, 3, 1, 2, 4, 7, 5, 6]),
            ..Spec::plain(
                vec![
                    IDR.to_vec(),
                    P.to_vec(),
                    P.to_vec(),
                    P.to_vec(),
                    IDR.to_vec(),
                    P.to_vec(),
                    P.to_vec(),
                    P.to_vec(),
                ],
                vec![1, 5],
            )
        };
        assert!(prove_bytes("closed-b", &closed).is_proven());
        // decode order I0 P3 B1 B2 | I5 B3.5.. : the second I (decoded 5th) is presented AFTER samples decoded later (6, 7)
        let open = Spec {
            pts: Some(vec![0, 3, 1, 2, 6, 4, 5, 7]),
            ..Spec::plain(
                vec![
                    IDR.to_vec(),
                    P.to_vec(),
                    P.to_vec(),
                    P.to_vec(),
                    IDR.to_vec(),
                    P.to_vec(),
                    P.to_vec(),
                    P.to_vec(),
                ],
                vec![1, 5],
            )
        };
        assert_eq!(
            prove_bytes("open-b", &open),
            AccessProof::NotProven(NotProven::LeadingPictures { sample: 5 })
        );
    }

    // ---- HEVC (Task 024): NAL header is 2 bytes, type = (b0 >> 1) & 0x3F ----
    const H_IDR_W_RADL: [u8; 7] = [0, 0, 0, 3, 0x26, 0x01, 0xAF];
    const H_IDR_N_LP: [u8; 7] = [0, 0, 0, 3, 0x28, 0x01, 0xAF];
    const H_TRAIL: [u8; 7] = [0, 0, 0, 3, 0x02, 0x01, 0xB0];
    const H_CRA: [u8; 7] = [0, 0, 0, 3, 0x2A, 0x01, 0xAF];
    fn hevc(samples: Vec<Vec<u8>>, sync: Vec<u32>) -> Spec {
        Spec {
            codec: b"hvc1",
            hevc: true,
            ..Spec::plain(samples, sync)
        }
    }
    /// VPS + SPS + PPS + prefix SEI (user data) + IDR_W_RADL: parameter sets in band (`hev1`, or some muxers).
    fn h_with_headers_idr() -> Vec<u8> {
        let mut v = vec![
            0, 0, 0, 3, 0x40, 0x01, 0x0C, 0, 0, 0, 3, 0x42, 0x01, 0x01, 0, 0, 0, 3, 0x44, 0x01,
            0xC1, 0, 0, 0, 5, 0x4E, 0x01, 0x05, 0x01, 0xAA,
        ];
        v.extend_from_slice(&H_IDR_W_RADL);
        v
    }

    #[test]
    fn hevc_idr_only_sync_samples_are_proven() {
        let spec = hevc(
            vec![
                H_IDR_W_RADL.to_vec(),
                H_TRAIL.to_vec(),
                H_TRAIL.to_vec(),
                H_IDR_N_LP.to_vec(),
                H_TRAIL.to_vec(),
            ],
            vec![1, 4],
        );
        assert_eq!(
            prove_bytes("h-ok", &spec),
            AccessProof::ClosedIdr {
                samples: 5,
                sync: 2
            }
        );
    }

    #[test]
    fn hevc_parameter_sets_and_sei_before_the_slice_are_skipped() {
        let spec = hevc(
            vec![h_with_headers_idr(), H_TRAIL.to_vec(), h_with_headers_idr()],
            vec![1, 3],
        );
        assert!(prove_bytes("h-hdr", &spec).is_proven());
    }

    /// A CRA is a random access point but may have RASL pictures: never claimed as a safe start, whatever the container says.
    #[test]
    fn a_hevc_cra_sync_sample_is_not_proven() {
        let spec = hevc(
            vec![
                H_IDR_W_RADL.to_vec(),
                H_TRAIL.to_vec(),
                H_CRA.to_vec(),
                H_TRAIL.to_vec(),
            ],
            vec![1, 3],
        );
        assert_eq!(
            prove_bytes("h-cra", &spec),
            AccessProof::NotProven(NotProven::NonIdrSync { sample: 3 })
        );
    }

    #[test]
    fn hevc_closed_gop_with_b_frames_is_proven_and_open_gop_is_not() {
        let samples = || {
            vec![
                H_IDR_W_RADL.to_vec(),
                H_TRAIL.to_vec(),
                H_TRAIL.to_vec(),
                H_TRAIL.to_vec(),
                H_IDR_W_RADL.to_vec(),
                H_TRAIL.to_vec(),
                H_TRAIL.to_vec(),
                H_TRAIL.to_vec(),
            ]
        };
        let closed = Spec {
            pts: Some(vec![0, 3, 1, 2, 4, 7, 5, 6]),
            ..hevc(samples(), vec![1, 5])
        };
        assert!(prove_bytes("h-closed", &closed).is_proven());
        // an IDR presented after pictures that are decoded later (RADL/RASL-like reordering across it): open in the presentation order
        let open = Spec {
            pts: Some(vec![0, 3, 1, 2, 6, 4, 5, 7]),
            ..hevc(samples(), vec![1, 5])
        };
        assert_eq!(
            prove_bytes("h-open", &open),
            AccessProof::NotProven(NotProven::LeadingPictures { sample: 5 })
        );
    }

    /// `hev1`: the parameter sets live in the stream (not only in `hvcC`); the access proof reads them as it reads `hvc1`.
    #[test]
    fn a_hev1_sample_entry_with_in_band_parameter_sets_is_proven() {
        let spec = Spec {
            codec: b"hev1",
            ..hevc(
                vec![h_with_headers_idr(), H_TRAIL.to_vec(), h_with_headers_idr()],
                vec![1, 3],
            )
        };
        assert_eq!(
            prove_bytes("h-hev1", &spec),
            AccessProof::ClosedIdr {
                samples: 3,
                sync: 2
            }
        );
    }

    /// NAL lengths of 2 bytes (`lengthSizeMinusOne` = 1) are read with the right width: IDR is proven, a CRA is still refused.
    #[test]
    fn hevc_two_byte_nal_lengths_are_read() {
        let idr = || vec![0, 3, 0x26, 0x01, 0xAF];
        let trail = || vec![0, 3, 0x02, 0x01, 0xB0];
        let cra = || vec![0, 3, 0x2A, 0x01, 0xAF];
        let spec = |samples: Vec<Vec<u8>>, sync: Vec<u32>| Spec {
            length_size_minus_one: 1,
            ..hevc(samples, sync)
        };
        assert!(prove_bytes("h-len2", &spec(vec![idr(), trail(), idr()], vec![1, 3])).is_proven());
        assert_eq!(
            prove_bytes("h-len2-cra", &spec(vec![idr(), trail(), cra()], vec![1, 3])),
            AccessProof::NotProven(NotProven::NonIdrSync { sample: 3 })
        );
    }

    /// A stream whose FIRST sample is a CRA (a clip cut from the middle of an open GOP) has no proven start at all: refused at sample 1, never guessed.
    #[test]
    fn a_hevc_cra_as_the_first_sample_is_not_proven() {
        let spec = hevc(
            vec![H_CRA.to_vec(), H_TRAIL.to_vec(), H_IDR_W_RADL.to_vec()],
            vec![1, 3],
        );
        assert_eq!(
            prove_bytes("h-cra-first", &spec),
            AccessProof::NotProven(NotProven::NonIdrSync { sample: 1 })
        );
    }

    /// A recovery point with a positive recovery_poc_cnt (HEVC: se(v)) on a non-IDR sync sample is gradual refresh, exactly as in AVC; a zero count is not.
    #[test]
    fn hevc_recovery_point_counts_are_signed() {
        // se(v): codeNum 1 -> +1 (bits 010), codeNum 2 -> -1 (011), codeNum 0 -> 0 (1)
        let msg = |byte: u8| {
            let mut v = vec![0, 0, 0, 6, 0x4E, 0x01, 0x06, 0x01, byte, 0x80];
            v.extend_from_slice(&H_CRA);
            v
        };
        let spec = |byte: u8| {
            hevc(
                vec![
                    H_IDR_W_RADL.to_vec(),
                    H_TRAIL.to_vec(),
                    msg(byte),
                    H_TRAIL.to_vec(),
                ],
                vec![1, 3],
            )
        };
        assert_eq!(
            class_bytes("h-rec+", &spec(0x50)).1,
            ExactSeekClass::SequentialFromStart
        );
        assert_eq!(
            class_bytes("h-rec-", &spec(0x60)).1,
            ExactSeekClass::Standard
        );
        assert_eq!(
            class_bytes("h-rec0", &spec(0x80)).1,
            ExactSeekClass::Standard
        );
        // in every case the CRA sample is NOT a proven start
        assert!(!prove_bytes("h-rec-p", &spec(0x80)).is_proven());
    }

    /// Only the base layer is understood: a slice of another layer (nuh_layer_id != 0), a zero temporal_id_plus1 and a set forbidden bit are refused.
    #[test]
    fn hevc_enhancement_layers_and_corrupt_headers_are_refused() {
        let bad = |hdr: [u8; 2]| {
            let nal = vec![0, 0, 0, 3, hdr[0], hdr[1], 0xAF];
            hevc(vec![nal], vec![1])
        };
        for (tag, hdr) in [
            ("layer", [0x26, 0x09]),
            ("tid0", [0x26, 0x00]),
            ("forbidden", [0xA6, 0x01]),
        ] {
            assert_eq!(
                prove_bytes(&format!("h-{tag}"), &bad(hdr)),
                AccessProof::NotProven(NotProven::Malformed("NAL units of a sync sample")),
                "{tag}"
            );
        }
    }

    /// An `hvc1` entry without an `hvcC` box (and an `avc1` entry with only an `hvcC`) is not understood.
    #[test]
    fn a_sample_entry_without_its_configuration_box_is_refused() {
        let no_hvcc = Spec {
            codec: b"hvc1",
            hevc: false,
            ..Spec::plain(vec![H_IDR_W_RADL.to_vec()], vec![1])
        };
        assert_eq!(
            prove_bytes("h-nocfg", &no_hvcc),
            AccessProof::NotProven(NotProven::UnsupportedCodec)
        );
        let wrong = Spec {
            codec: b"avc1",
            hevc: true,
            ..Spec::plain(vec![IDR.to_vec()], vec![1])
        };
        assert_eq!(
            prove_bytes("a-nocfg", &wrong),
            AccessProof::NotProven(NotProven::UnsupportedCodec)
        );
    }

    #[test]
    fn no_sync_table_not_avc_fragmented_and_first_sample_are_refused() {
        let base = || vec![IDR.to_vec(), P.to_vec()];
        let hevc = Spec {
            codec: b"hvc1",
            ..Spec::plain(base(), vec![1])
        };
        assert_eq!(
            prove_bytes("hevc", &hevc),
            AccessProof::NotProven(NotProven::UnsupportedCodec)
        );
        let frag = Spec {
            fragmented: true,
            ..Spec::plain(base(), vec![1])
        };
        assert_eq!(
            prove_bytes("frag", &frag),
            AccessProof::NotProven(NotProven::Fragmented)
        );
        let first = Spec::plain(vec![P.to_vec(), IDR.to_vec()], vec![2]);
        assert_eq!(
            prove_bytes("first", &first),
            AccessProof::NotProven(NotProven::FirstSampleNotSync)
        );
        let none = Spec::plain(base(), vec![]);
        assert_eq!(
            prove_bytes("nosync", &none),
            AccessProof::NotProven(NotProven::NoSyncTable)
        );
    }

    #[test]
    fn a_sample_outside_the_file_and_a_cancelled_proof_are_not_proven() {
        let cut = Spec {
            truncate_mdat: 200,
            ..Spec::plain(vec![IDR.to_vec(), P.to_vec()], vec![1])
        };
        assert!(
            !prove_bytes("cut", &cut).is_proven(),
            "a damaged file is never proven"
        );
        let dir = std::env::temp_dir().join(format!("mf-gop-test-{}-cancel", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.mp4");
        let spec = Spec::plain(vec![IDR.to_vec(), P.to_vec()], vec![1]);
        std::fs::File::create(&p)
            .unwrap()
            .write_all(&build(&spec))
            .unwrap();
        let r = prove_access_points(&p, &AtomicBool::new(true));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(r, AccessProof::NotProven(NotProven::Cancelled));
    }

    /// The map lists EVERY faulty sync sample (the editor needs all of them, not the first), and `is_unsafe` uses 0-based decode indexes.
    #[test]
    fn the_access_map_lists_every_unsafe_sync_sample() {
        let spec = Spec::plain(
            vec![
                IDR.to_vec(),
                P.to_vec(),
                NON_IDR_I.to_vec(),
                P.to_vec(),
                IDR.to_vec(),
                NON_IDR_I.to_vec(),
            ],
            vec![1, 3, 5, 6],
        );
        let dir = std::env::temp_dir().join(format!("mf-gop-test-{}-map", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.mp4");
        std::fs::File::create(&p)
            .unwrap()
            .write_all(&build(&spec))
            .unwrap();
        let m = scan_access_points(&p, &AtomicBool::new(false)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!((m.samples, m.sync), (6, 4));
        assert_eq!(
            m.faults,
            vec![(3, SyncFault::NonIdr), (6, SyncFault::NonIdr)]
        );
        assert!(m.is_unsafe(2) && m.is_unsafe(5));
        assert!(!m.is_unsafe(0) && !m.is_unsafe(4) && !m.is_unsafe(1));
        assert!(!m.is_closed());
    }

    /// Review finding (Task 021): a top-level box with a 64-bit size that wraps the position must end the walk, never loop or panic.
    #[test]
    fn a_hostile_64_bit_box_size_does_not_hang_or_panic() {
        let mut data = mk_box(b"ftyp", b"isom\0\0\0\0isom");
        data.extend_from_slice(&1u32.to_be_bytes());
        data.extend_from_slice(b"free");
        data.extend_from_slice(&(u64::MAX - 8).to_be_bytes());
        data.extend_from_slice(&[0u8; 16]);
        let dir = std::env::temp_dir().join(format!("mf-gop-test-{}-hostile", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.mp4");
        std::fs::write(&p, &data).unwrap();
        let r = prove_access_points(&p, &AtomicBool::new(false));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(r, AccessProof::NotProven(NotProven::NoMoov));
        // the same inside a moov payload (boxes())
        let mut inner = 1u32.to_be_bytes().to_vec();
        inner.extend_from_slice(b"trak");
        inner.extend_from_slice(&(u64::MAX - 4).to_be_bytes());
        assert!(boxes(&inner).is_empty());
    }

    #[test]
    fn a_missing_file_and_a_non_mp4_are_not_proven() {
        let r = prove_access_points(
            Path::new("Z:/definitely/not/here.mp4"),
            &AtomicBool::new(false),
        );
        assert!(matches!(
            r,
            AccessProof::NotProven(NotProven::Unreadable(_))
        ));
        let dir = std::env::temp_dir().join(format!("mf-gop-test-{}-notmp4", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.bin");
        std::fs::write(&p, [0u8; 64]).unwrap();
        let r = prove_access_points(&p, &AtomicBool::new(false));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(r, AccessProof::NotProven(NotProven::NotMp4));
    }
}
