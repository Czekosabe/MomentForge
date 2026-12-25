//! A small, strict reader of the ISO base media structure of the session files: the init segment (`moov`: tracks, handlers, time scales) and the media
//! fragments (`moof`+`mdat`: the exact decode time and duration of every track). It is the evidence that a fragment is COMPLETE: the boxes must tile the
//! file exactly, every `moof` must be followed by its `mdat`, and the `mdat` must hold every byte the `trun` boxes announce.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoxError {
    Truncated(&'static str),
    Malformed(&'static str),
    NoMedia,
}

impl fmt::Display for BoxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BoxError::Truncated(w) => write!(f, "truncated: {w}"),
            BoxError::Malformed(w) => write!(f, "malformed: {w}"),
            BoxError::NoMedia => write!(f, "no moof+mdat"),
        }
    }
}

impl std::error::Error for BoxError {}

#[derive(Debug, Clone, Copy)]
struct BoxRef<'a> {
    kind: [u8; 4],
    payload: &'a [u8],
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    b.get(at..at + 8)
        .map(|s| u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

/// Splits a byte range into the boxes that tile it exactly.
fn boxes(data: &[u8]) -> Result<Vec<BoxRef<'_>>, BoxError> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at < data.len() {
        let size = be32(data, at).ok_or(BoxError::Truncated("box header"))? as usize;
        let kind: [u8; 4] = data
            .get(at + 4..at + 8)
            .and_then(|s| s.try_into().ok())
            .ok_or(BoxError::Truncated("box type"))?;
        let (head, total) = match size {
            0 => (8, data.len() - at),
            1 => {
                let big = be64(data, at + 8).ok_or(BoxError::Truncated("large size"))?;
                (
                    16,
                    usize::try_from(big).map_err(|_| BoxError::Malformed("size"))?,
                )
            }
            n => (8, n),
        };
        if total < head || at + total > data.len() {
            return Err(BoxError::Truncated("box body"));
        }
        out.push(BoxRef {
            kind,
            payload: &data[at + head..at + total],
        });
        at += total;
    }
    Ok(out)
}

fn find<'a>(list: &[BoxRef<'a>], kind: &[u8; 4]) -> Option<BoxRef<'a>> {
    list.iter().copied().find(|b| &b.kind == kind)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackInit {
    pub id: u32,
    /// `vide` or `soun`.
    pub handler: [u8; 4],
    pub timescale: u32,
    /// The title/name written by the muxer (`hdlr` name), when present.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitInfo {
    pub tracks: Vec<TrackInit>,
}

impl InitInfo {
    pub fn video(&self) -> Option<&TrackInit> {
        self.tracks.iter().find(|t| &t.handler == b"vide")
    }
    pub fn audio(&self) -> Vec<&TrackInit> {
        self.tracks
            .iter()
            .filter(|t| &t.handler == b"soun")
            .collect()
    }
}

pub fn parse_init(data: &[u8]) -> Result<InitInfo, BoxError> {
    let top = boxes(data)?;
    let moov = find(&top, b"moov").ok_or(BoxError::Malformed("no moov"))?;
    let mut tracks = Vec::new();
    for trak in boxes(moov.payload)?
        .into_iter()
        .filter(|b| &b.kind == b"trak")
    {
        let inner = boxes(trak.payload)?;
        let tkhd = find(&inner, b"tkhd").ok_or(BoxError::Malformed("no tkhd"))?;
        let id = match tkhd.payload.first() {
            Some(1) => be32(tkhd.payload, 20),
            _ => be32(tkhd.payload, 12),
        }
        .ok_or(BoxError::Truncated("tkhd"))?;
        let mdia = find(&inner, b"mdia").ok_or(BoxError::Malformed("no mdia"))?;
        let m = boxes(mdia.payload)?;
        let mdhd = find(&m, b"mdhd").ok_or(BoxError::Malformed("no mdhd"))?;
        let timescale = match mdhd.payload.first() {
            Some(1) => be32(mdhd.payload, 20),
            _ => be32(mdhd.payload, 12),
        }
        .ok_or(BoxError::Truncated("mdhd"))?;
        let hdlr = find(&m, b"hdlr").ok_or(BoxError::Malformed("no hdlr"))?;
        let handler: [u8; 4] = hdlr
            .payload
            .get(8..12)
            .and_then(|s| s.try_into().ok())
            .ok_or(BoxError::Truncated("hdlr"))?;
        let name = hdlr
            .payload
            .get(24..)
            .map(|s| {
                String::from_utf8_lossy(s)
                    .trim_end_matches('\0')
                    .to_string()
            })
            .unwrap_or_default();
        if timescale == 0 {
            return Err(BoxError::Malformed("zero time scale"));
        }
        tracks.push(TrackInit {
            id,
            handler,
            timescale,
            name,
        });
    }
    if tracks.is_empty() {
        return Err(BoxError::Malformed("no tracks"));
    }
    Ok(InitInfo { tracks })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackFragment {
    pub track_id: u32,
    /// `tfdt`: the decode time of the first sample, in the time scale of the track.
    pub base_dts: u64,
    /// The sum of the sample durations announced by the `trun` boxes (time scale of the track).
    pub duration: u64,
    pub samples: u32,
    /// The first sample is a sync sample (an IDR for video): the fragment decodes on its own.
    pub starts_with_sync: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FragmentInfo {
    pub bytes: u64,
    pub tracks: Vec<TrackFragment>,
}

impl FragmentInfo {
    pub fn track(&self, id: u32) -> Option<&TrackFragment> {
        self.tracks.iter().find(|t| t.track_id == id)
    }
}

/// Verifies that `data` is ONE complete media fragment and returns what it holds. Every defect is an error: a fragment that is not provably complete is
/// never used.
pub fn parse_fragment(data: &[u8]) -> Result<FragmentInfo, BoxError> {
    let top = boxes(data)?;
    let mut tracks = Vec::new();
    let mut expect_mdat_bytes: Option<u64> = None;
    let mut mdats = 0usize;
    let mut moofs = 0usize;
    for b in &top {
        match &b.kind {
            b"moof" => {
                moofs += 1;
                if expect_mdat_bytes.is_some() {
                    return Err(BoxError::Malformed("moof without mdat"));
                }
                let mut total = 0u64;
                for traf in boxes(b.payload)?.into_iter().filter(|x| &x.kind == b"traf") {
                    let (tf, bytes) = parse_traf(traf.payload)?;
                    total += bytes;
                    tracks.push(tf);
                }
                expect_mdat_bytes = Some(total);
            }
            b"mdat" => {
                mdats += 1;
                match expect_mdat_bytes.take() {
                    Some(n) if n <= b.payload.len() as u64 => {}
                    Some(_) => return Err(BoxError::Truncated("mdat shorter than the samples")),
                    None => return Err(BoxError::Malformed("mdat without moof")),
                }
            }
            _ => {}
        }
    }
    if expect_mdat_bytes.is_some() {
        return Err(BoxError::Truncated("moof without its mdat"));
    }
    if moofs == 0 || moofs != mdats {
        return Err(BoxError::NoMedia);
    }
    Ok(FragmentInfo {
        bytes: data.len() as u64,
        tracks,
    })
}

/// One sample of a track fragment (the fields of a `trun` entry, resolved against the `tfhd` defaults).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub duration: u32,
    pub size: u32,
    /// `sample_flags` (bit 16 = not a sync sample); the first sample of a `trun` without its own flags uses the `first_sample_flags`.
    pub flags: u32,
    /// Composition time offset (pts - dts) in track time units.
    pub cts_offset: i32,
}

/// A track fragment with its samples: what is needed to plan an exact cut and to patch the decode time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrafDetail {
    pub track_id: u32,
    pub base_dts: u64,
    pub samples: Vec<Sample>,
}

fn traf_detail(payload: &[u8]) -> Result<TrafDetail, BoxError> {
    let inner = boxes(payload)?;
    let tfhd = find(&inner, b"tfhd").ok_or(BoxError::Malformed("no tfhd"))?;
    let flags = be32(tfhd.payload, 0).ok_or(BoxError::Truncated("tfhd"))? & 0x00FF_FFFF;
    let track_id = be32(tfhd.payload, 4).ok_or(BoxError::Truncated("tfhd id"))?;
    let mut at = 8usize;
    if flags & 0x01 != 0 {
        at += 8;
    }
    if flags & 0x02 != 0 {
        at += 4;
    }
    let default_duration = if flags & 0x08 != 0 {
        let v = be32(tfhd.payload, at).ok_or(BoxError::Truncated("tfhd default duration"))?;
        at += 4;
        v
    } else {
        0
    };
    let default_size = if flags & 0x10 != 0 {
        be32(tfhd.payload, at).ok_or(BoxError::Truncated("tfhd default size"))?
    } else {
        0
    };
    let tfdt = find(&inner, b"tfdt").ok_or(BoxError::Malformed("no tfdt"))?;
    let base_dts = match tfdt.payload.first() {
        Some(1) => be64(tfdt.payload, 4),
        _ => be32(tfdt.payload, 4).map(u64::from),
    }
    .ok_or(BoxError::Truncated("tfdt"))?;
    let mut samples = Vec::new();
    for trun in inner.iter().filter(|x| &x.kind == b"trun") {
        let p = trun.payload;
        let version = p.first().copied().unwrap_or(0);
        let tflags = be32(p, 0).ok_or(BoxError::Truncated("trun"))? & 0x00FF_FFFF;
        let count = be32(p, 4).ok_or(BoxError::Truncated("trun count"))? as usize;
        let mut off = 8usize;
        if tflags & 0x001 != 0 {
            off += 4;
        }
        let first_flags = if tflags & 0x004 != 0 {
            let v = be32(p, off).ok_or(BoxError::Truncated("trun first flags"))?;
            off += 4;
            Some(v)
        } else {
            None
        };
        for i in 0..count {
            let mut sm = Sample {
                duration: default_duration,
                size: default_size,
                flags: 0,
                cts_offset: 0,
            };
            if tflags & 0x100 != 0 {
                sm.duration = be32(p, off).ok_or(BoxError::Truncated("trun duration"))?;
                off += 4;
            }
            if tflags & 0x200 != 0 {
                sm.size = be32(p, off).ok_or(BoxError::Truncated("trun size"))?;
                off += 4;
            }
            let mut own_flags = None;
            if tflags & 0x400 != 0 {
                own_flags = Some(be32(p, off).ok_or(BoxError::Truncated("trun flags"))?);
                off += 4;
            }
            if tflags & 0x800 != 0 {
                let raw = be32(p, off).ok_or(BoxError::Truncated("trun cts"))?;
                // version 0 is unsigned, version 1 signed; a real offset never needs the top bit
                sm.cts_offset = if version == 0 {
                    i32::try_from(raw).unwrap_or(i32::MAX)
                } else {
                    raw as i32
                };
                off += 4;
            }
            sm.flags = own_flags
                .or(if i == 0 { first_flags } else { None })
                .unwrap_or(0);
            samples.push(sm);
        }
    }
    if samples.is_empty() {
        return Err(BoxError::Malformed("empty trun"));
    }
    Ok(TrafDetail {
        track_id,
        base_dts,
        samples,
    })
}

fn parse_traf(payload: &[u8]) -> Result<(TrackFragment, u64), BoxError> {
    let d = traf_detail(payload)?;
    let first = d.samples[0];
    Ok((
        TrackFragment {
            track_id: d.track_id,
            base_dts: d.base_dts,
            duration: d.samples.iter().map(|s| u64::from(s.duration)).sum(),
            samples: d.samples.len() as u32,
            // bit 16 = sample_is_non_sync_sample
            starts_with_sync: first.flags & 0x0001_0000 == 0,
        },
        d.samples.iter().map(|s| u64::from(s.size)).sum(),
    ))
}

/// The samples of every track of ONE complete fragment (the fragment is verified like in [`parse_fragment`] first).
pub fn fragment_detail(data: &[u8]) -> Result<Vec<TrafDetail>, BoxError> {
    parse_fragment(data)?;
    let mut out = Vec::new();
    for b in boxes(data)?.into_iter().filter(|b| &b.kind == b"moof") {
        for traf in boxes(b.payload)?.into_iter().filter(|x| &x.kind == b"traf") {
            out.push(traf_detail(traf.payload)?);
        }
    }
    Ok(out)
}

/// The `avcC` record of the first video sample entry (the decoder configuration a copied picture depends on).
#[must_use]
pub fn avcc(init: &[u8]) -> Option<Vec<u8>> {
    let at = init.windows(4).position(|w| w == b"avcC")?;
    let size = be32(init, at.checked_sub(4)?)? as usize;
    init.get(at + 4..at + size.checked_sub(4)?)
        .map(<[u8]>::to_vec)
}

/// The edit lists of the init segment: (track id, [(segment duration in movie units, media time)]). Reported, never applied.
#[must_use]
pub fn edit_lists(init: &[u8]) -> Vec<(u32, Vec<(u64, i64)>)> {
    let mut out = Vec::new();
    let Ok(top) = boxes(init) else { return out };
    let Some(moov) = find(&top, b"moov") else {
        return out;
    };
    let Ok(traks) = boxes(moov.payload) else {
        return out;
    };
    for trak in traks.into_iter().filter(|b| &b.kind == b"trak") {
        let Ok(inner) = boxes(trak.payload) else {
            continue;
        };
        let id = find(&inner, b"tkhd")
            .and_then(|t| match t.payload.first() {
                Some(1) => be32(t.payload, 20),
                _ => be32(t.payload, 12),
            })
            .unwrap_or(0);
        let mut list = Vec::new();
        if let Some(edts) = find(&inner, b"edts")
            && let Ok(e) = boxes(edts.payload)
            && let Some(elst) = find(&e, b"elst")
        {
            let p = elst.payload;
            let v1 = p.first() == Some(&1);
            let n = be32(p, 4).unwrap_or(0) as usize;
            let mut at = 8usize;
            for _ in 0..n {
                let (dur, mt, step) = if v1 {
                    (be64(p, at), be64(p, at + 8).map(|v| v as i64), 20)
                } else {
                    (
                        be32(p, at).map(u64::from),
                        be32(p, at + 4).map(|v| i64::from(v as i32)),
                        12,
                    )
                };
                if let (Some(d), Some(m)) = (dur, mt) {
                    list.push((d, m));
                }
                at += step;
            }
        }
        out.push((id, list));
    }
    out
}

/// Rewrites, inside ONE fragment (`moof` + `mdat`), the decode time (`tfdt`) and the track id (`tfhd`) of its first track fragment. The size of the fragment does
/// not change, so every offset inside it stays valid. Returns the previous decode time.
pub fn retime_fragment(
    frag: &mut [u8],
    select_track: Option<u32>,
    new_track_id: u32,
    new_base_dts: u64,
) -> Result<u64, BoxError> {
    let top = boxes(frag)?;
    let moof = top
        .iter()
        .find(|b| &b.kind == b"moof")
        .ok_or(BoxError::NoMedia)?;
    let moof_start = moof.payload.as_ptr() as usize - frag.as_ptr() as usize;
    let inner = boxes(moof.payload)?;
    // the track fragment of the wanted track (a fragment may carry several); the only one when no track is named
    let traf = inner
        .iter()
        .filter(|b| &b.kind == b"traf")
        .find(|t| {
            select_track.is_none_or(|want| {
                boxes(t.payload)
                    .ok()
                    .and_then(|tin| find(&tin, b"tfhd").and_then(|h| be32(h.payload, 4)))
                    == Some(want)
            })
        })
        .ok_or(BoxError::Malformed("no traf"))?;
    let traf_start = moof_start + (traf.payload.as_ptr() as usize - moof.payload.as_ptr() as usize);
    let tin = boxes(traf.payload)?;
    let tfhd = find(&tin, b"tfhd").ok_or(BoxError::Malformed("no tfhd"))?;
    let tfdt = find(&tin, b"tfdt").ok_or(BoxError::Malformed("no tfdt"))?;
    let tfhd_at = traf_start + (tfhd.payload.as_ptr() as usize - traf.payload.as_ptr() as usize);
    let tfdt_at = traf_start + (tfdt.payload.as_ptr() as usize - traf.payload.as_ptr() as usize);
    let v1 = tfdt.payload.first() == Some(&1);
    let old = if v1 {
        be64(tfdt.payload, 4)
    } else {
        be32(tfdt.payload, 4).map(u64::from)
    }
    .ok_or(BoxError::Truncated("tfdt"))?;
    frag[tfhd_at + 4..tfhd_at + 8].copy_from_slice(&new_track_id.to_be_bytes());
    if v1 {
        frag[tfdt_at + 4..tfdt_at + 12].copy_from_slice(&new_base_dts.to_be_bytes());
    } else {
        let v = u32::try_from(new_base_dts).map_err(|_| BoxError::Malformed("tfdt overflow"))?;
        frag[tfdt_at + 4..tfdt_at + 8].copy_from_slice(&v.to_be_bytes());
    }
    Ok(old)
}

/// FNV-1a 64-bit: a fast checksum of a fragment file (detects damage and replacement; not a security hash).
#[must_use]
pub fn fnv1a(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Splits a byte stream that holds an init segment followed by whole fragments (`moof`+`mdat` pairs) into the init part and the fragments.
pub fn split_fragments(data: &[u8]) -> Result<(Vec<u8>, Vec<Vec<u8>>), BoxError> {
    let mut at = 0usize;
    let mut init_end = 0usize;
    let mut frags: Vec<Vec<u8>> = Vec::new();
    let mut cur_start: Option<usize> = None;
    while at < data.len() {
        let size = be32(data, at).ok_or(BoxError::Truncated("box header"))? as usize;
        let kind = data
            .get(at + 4..at + 8)
            .ok_or(BoxError::Truncated("box type"))?;
        if size < 8 || at + size > data.len() {
            return Err(BoxError::Truncated("box body"));
        }
        match kind {
            b"moof" => cur_start = Some(at),
            b"mdat" => {
                let start = cur_start
                    .take()
                    .ok_or(BoxError::Malformed("mdat without moof"))?;
                frags.push(data[start..at + size].to_vec());
            }
            b"ftyp" | b"moov" => init_end = at + size,
            _ => {}
        }
        at += size;
    }
    Ok((data[..init_end].to_vec(), frags))
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------------
// Track extraction (Task 052): a fragment that holds only some of its tracks, so that a process that needs only the audio is not fed the video bytes.
// ---------------------------------------------------------------------------------------------------------------------------------------------------------

/// One box of a file: (kind, start of the box, end of the box, size of the box header).
type BoxSpan = ([u8; 4], usize, usize, usize);

/// Every box that tiles `data`.
fn spans(data: &[u8]) -> Result<Vec<BoxSpan>, BoxError> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at < data.len() {
        let size = be32(data, at).ok_or(BoxError::Truncated("box header"))? as usize;
        let kind: [u8; 4] = data
            .get(at + 4..at + 8)
            .and_then(|s| s.try_into().ok())
            .ok_or(BoxError::Truncated("box type"))?;
        let (head, total) = match size {
            0 => (8, data.len() - at),
            1 => (
                16,
                usize::try_from(be64(data, at + 8).ok_or(BoxError::Truncated("large size"))?)
                    .map_err(|_| BoxError::Malformed("size"))?,
            ),
            n => (8, n),
        };
        if total < head || at + total > data.len() {
            return Err(BoxError::Truncated("box body"));
        }
        out.push((kind, at, at + total, head));
        at += total;
    }
    Ok(out)
}

/// A fragment (`moof` + `mdat`) rebuilt so that it holds only the track fragments of the tracks in `keep` (in their original order). The samples of those
/// tracks are copied byte for byte; every `trun` data offset is recomputed and every kept track fragment is marked "base data offset = start of the moof".
/// Everything else is refused (`Err`): several `moof`s, a `tfhd` with an explicit base data offset, sample data outside the `mdat`, a kept track that is absent.
/// The caller verifies the checksum of the WHOLE original fragment before this is used (the integrity check is not weakened by cutting the data down).
pub fn extract_tracks(frag: &[u8], keep: &[u32]) -> Result<Vec<u8>, BoxError> {
    let top = spans(frag)?;
    let moofs: Vec<_> = top.iter().filter(|b| &b.0 == b"moof").collect();
    let mdats: Vec<_> = top.iter().filter(|b| &b.0 == b"mdat").collect();
    let &&(_, moof_start, moof_end, moof_head) = moofs.first().ok_or(BoxError::NoMedia)?;
    let &&(_, mdat_start, mdat_end, mdat_head) = mdats.first().ok_or(BoxError::NoMedia)?;
    if moofs.len() != 1 || mdats.len() != 1 || mdat_start < moof_end {
        return Err(BoxError::Malformed(
            "not exactly one moof followed by one mdat",
        ));
    }
    let mdat_data = mdat_start + mdat_head..mdat_end;
    let children = spans(&frag[moof_start + moof_head..moof_end])?;
    struct Kept {
        /// the rebuilt box bytes of the traf (data offsets patched later)
        bytes: Vec<u8>,
        /// absolute positions (in `frag`) of the first sample byte and the byte after the last one
        orig: (usize, usize),
        /// positions inside `bytes` of the trun `data_offset` fields that exist, with the original absolute data position they pointed to
        offsets: Vec<(usize, usize)>,
    }
    let mut kept: Vec<Kept> = Vec::new();
    let mut other: Vec<u8> = Vec::new();
    let mut prev_end: Option<usize> = None;
    for &(kind, s, e, h) in &children {
        let abs_s = moof_start + moof_head + s;
        let abs_e = moof_start + moof_head + e;
        let whole = &frag[abs_s..abs_e];
        if &kind != b"traf" {
            other.extend_from_slice(whole);
            continue;
        }
        let payload = &frag[abs_s + h..abs_e];
        let inner = spans(payload)?;
        let tfhd = inner
            .iter()
            .find(|b| &b.0 == b"tfhd")
            .ok_or(BoxError::Malformed("no tfhd"))?;
        let tfhd_p = &payload[tfhd.1 + tfhd.3..tfhd.2];
        let flags = be32(tfhd_p, 0).ok_or(BoxError::Truncated("tfhd"))? & 0x00FF_FFFF;
        let id = be32(tfhd_p, 4).ok_or(BoxError::Truncated("tfhd id"))?;
        if flags & 0x01 != 0 {
            return Err(BoxError::Malformed(
                "an explicit base data offset is not supported",
            ));
        }
        let detail = traf_detail(payload)?;
        let size: usize = detail.samples.iter().map(|x| x.size as usize).sum();
        // the base of the data offsets: the start of the moof (default-base-is-moof, or the first track fragment), else the end of the previous data
        let base = if flags & 0x02_0000 != 0 || prev_end.is_none() {
            moof_start
        } else {
            prev_end.unwrap_or(moof_start)
        };
        let mut first_data: Option<usize> = None;
        let mut offsets = Vec::new();
        let mut bytes = whole.to_vec();
        let mut cursor_in_data: Option<usize> = None;
        for t in inner.iter().filter(|b| &b.0 == b"trun") {
            let tp = &payload[t.1 + t.3..t.2];
            let tflags = be32(tp, 0).ok_or(BoxError::Truncated("trun"))? & 0x00FF_FFFF;
            if tflags & 0x001 != 0 {
                let raw = be32(tp, 8).ok_or(BoxError::Truncated("trun data offset"))? as i32;
                let pos = usize::try_from(base as i64 + i64::from(raw))
                    .map_err(|_| BoxError::Malformed("data offset"))?;
                first_data.get_or_insert(pos);
                cursor_in_data = Some(pos);
                // the field sits at payload offset 8 of the trun, i.e. h (traf head) + t.1 + t.3 + 8 inside `whole`
                offsets.push((h + t.1 + t.3 + 8, pos));
            }
        }
        let _ = cursor_in_data;
        let start = first_data.ok_or(BoxError::Malformed(
            "a track fragment without a data offset",
        ))?;
        if start < mdat_data.start || start + size > mdat_data.end {
            return Err(BoxError::Malformed("sample data outside the mdat"));
        }
        prev_end = Some(start + size);
        if keep.contains(&id) {
            // mark the base as the start of the moof (the rebuilt fragment has its own data layout)
            let tfhd_flags_at = h + tfhd.1 + tfhd.3;
            let nf = flags | 0x02_0000;
            bytes[tfhd_flags_at + 1..tfhd_flags_at + 4].copy_from_slice(&nf.to_be_bytes()[1..4]);
            kept.push(Kept {
                bytes,
                orig: (start, start + size),
                offsets,
            });
        }
    }
    if kept.len() != keep.len() {
        return Err(BoxError::Malformed(
            "a requested track is not in the fragment",
        ));
    }
    let moof_len = 8 + other.len() + kept.iter().map(|k| k.bytes.len()).sum::<usize>();
    let mdat_origin = moof_len + 8;
    let mut moof_body = other;
    let mut data = Vec::new();
    for k in &mut kept {
        let new_start = mdat_origin + data.len();
        for (at, orig_pos) in &k.offsets {
            let rel = orig_pos - k.orig.0;
            let off = i32::try_from(new_start + rel)
                .map_err(|_| BoxError::Malformed("offset overflow"))?;
            k.bytes[*at..*at + 4].copy_from_slice(&off.to_be_bytes());
        }
        data.extend_from_slice(&frag[k.orig.0..k.orig.1]);
        moof_body.extend_from_slice(&k.bytes);
    }
    let mut out = Vec::with_capacity(moof_len + 8 + data.len());
    out.extend_from_slice(&(moof_len as u32).to_be_bytes());
    out.extend_from_slice(b"moof");
    out.extend_from_slice(&moof_body);
    out.extend_from_slice(&((8 + data.len()) as u32).to_be_bytes());
    out.extend_from_slice(b"mdat");
    out.extend_from_slice(&data);
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_checksum_of_a_fragment_detects_any_changed_byte_and_a_changed_length() {
        // the published test vectors of FNV-1a 64
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
        let mut data = vec![7u8; 4096];
        let base = fnv1a(&data);
        for at in [0usize, 1, 2047, 4095] {
            data[at] ^= 1;
            assert_ne!(fnv1a(&data), base, "byte {at}");
            data[at] ^= 1;
        }
        assert_ne!(fnv1a(&data[..4095]), base, "a shorter file");
    }

    use super::*;

    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((8 + body.len()) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    fn fragment(id: u32, base: u32, durs: &[u32], sizes: &[u32], mdat_extra: usize) -> Vec<u8> {
        let tfhd = bx(
            b"tfhd",
            &[
                &[0u8, 0x02, 0, 0][..],
                &id.to_be_bytes(),
                &1u32.to_be_bytes(),
            ]
            .concat(),
        );
        let tfdt = bx(b"tfdt", &[&[0u8; 4][..], &base.to_be_bytes()].concat());
        let mut trun_body = vec![0u8, 0, 0x03, 0x00]; // duration + size present
        trun_body.extend_from_slice(&(durs.len() as u32).to_be_bytes());
        for (d, s) in durs.iter().zip(sizes) {
            trun_body.extend_from_slice(&d.to_be_bytes());
            trun_body.extend_from_slice(&s.to_be_bytes());
        }
        let trun = bx(b"trun", &trun_body);
        let traf = bx(b"traf", &[tfhd, tfdt, trun].concat());
        let moof = bx(b"moof", &traf);
        let total: u32 = sizes.iter().sum();
        let mdat = bx(b"mdat", &vec![0u8; total as usize + mdat_extra]);
        [moof, mdat].concat()
    }

    /// A fragment with several tracks: `tracks` = (id, base dts, sample sizes). Data offsets are relative to the moof (default-base-is-moof); each track's data
    /// is filled with a byte that names the track, so a wrong copy is visible.
    fn multi_fragment(tracks: &[(u32, u32, Vec<u32>)]) -> Vec<u8> {
        let build = |moof_len: usize| -> Vec<u8> {
            let mut trafs = Vec::new();
            let mut at = moof_len + 8;
            for (id, base, sizes) in tracks {
                let tfhd = bx(
                    b"tfhd",
                    &[
                        &[0u8, 0x02, 0, 0][..],
                        &id.to_be_bytes(),
                        &1u32.to_be_bytes(),
                    ]
                    .concat(),
                );
                let tfdt = bx(b"tfdt", &[&[0u8; 4][..], &base.to_be_bytes()].concat());
                let mut body = vec![0u8, 0, 0x03, 0x01]; // data offset + duration + size
                body.extend_from_slice(&(sizes.len() as u32).to_be_bytes());
                body.extend_from_slice(&(at as i32).to_be_bytes());
                for s in sizes {
                    body.extend_from_slice(&1024u32.to_be_bytes());
                    body.extend_from_slice(&s.to_be_bytes());
                }
                at += sizes.iter().sum::<u32>() as usize;
                trafs.extend(bx(b"traf", &[tfhd, tfdt, bx(b"trun", &body)].concat()));
            }
            bx(
                b"moof",
                &[bx(b"mfhd", &[0, 0, 0, 0, 0, 0, 0, 7]), trafs].concat(),
            )
        };
        let len = build(0).len();
        let moof = build(len);
        assert_eq!(moof.len(), len);
        let mut data = Vec::new();
        for (id, _, sizes) in tracks {
            data.extend(std::iter::repeat_n(
                *id as u8,
                sizes.iter().sum::<u32>() as usize,
            ));
        }
        [moof, bx(b"mdat", &data)].concat()
    }

    #[test]
    fn the_extracted_fragment_holds_only_the_kept_tracks_with_their_own_bytes_and_valid_offsets() {
        let f = multi_fragment(&[
            (1, 0, vec![100, 200, 300]),
            (2, 5, vec![10, 10]),
            (3, 9, vec![7, 8, 9]),
            (4, 2, vec![50]),
        ]);
        parse_fragment(&f).expect("the source is a valid fragment");
        let out = extract_tracks(&f, &[2, 4]).expect("extract");
        let info = parse_fragment(&out).expect("the result is a valid fragment");
        assert_eq!(
            info.tracks
                .iter()
                .map(|t| (t.track_id, t.base_dts, t.samples))
                .collect::<Vec<_>>(),
            vec![(2, 5, 2), (4, 2, 1)]
        );
        assert!(
            out.len() < f.len() / 4,
            "the video-sized track is gone: {} of {}",
            out.len(),
            f.len()
        );
        // every trun offset points at the bytes of its own track
        let d = fragment_detail(&out).expect("detail");
        let moof_len = u32::from_be_bytes([out[0], out[1], out[2], out[3]]) as usize;
        let mdat = &out[moof_len + 8..];
        assert_eq!(mdat.len(), 20 + 50);
        assert!(mdat[..20].iter().all(|b| *b == 2) && mdat[20..].iter().all(|b| *b == 4));
        assert_eq!(d.len(), 2);
        // the sizes and the order inside each track are unchanged
        assert_eq!(
            d[0].samples.iter().map(|s| s.size).collect::<Vec<_>>(),
            vec![10, 10]
        );
    }

    #[test]
    fn extracting_every_track_reproduces_the_same_samples_and_a_missing_track_is_an_error() {
        let f = multi_fragment(&[(1, 0, vec![4, 5]), (2, 0, vec![6])]);
        let all = extract_tracks(&f, &[1, 2]).expect("all");
        assert_eq!(
            parse_fragment(&all).expect("valid").tracks,
            parse_fragment(&f).expect("valid").tracks
        );
        assert_eq!(
            &all[all.len() - 15..],
            &f[f.len() - 15..],
            "the sample bytes are copied unchanged"
        );
        assert!(
            extract_tracks(&f, &[9]).is_err(),
            "an absent track is refused, not skipped"
        );
        assert!(
            extract_tracks(&f[..f.len() - 3], &[1]).is_err(),
            "a truncated fragment is refused"
        );
    }

    #[test]
    fn a_fragment_whose_data_leaves_the_mdat_is_refused() {
        let mut f = multi_fragment(&[(1, 0, vec![100])]);
        let n = f.len();
        f.truncate(n - 1);
        let len = f.len() as u32;
        let mdat_at = f.windows(4).position(|w| w == b"mdat").expect("mdat") - 4;
        f[mdat_at..mdat_at + 4].copy_from_slice(&(len - mdat_at as u32).to_be_bytes());
        assert!(extract_tracks(&f, &[1]).is_err());
    }

    #[test]
    fn a_complete_fragment_reports_the_exact_time_and_duration() {
        let f = fragment(1, 90_000, &[1500, 1500, 1500], &[10, 20, 30], 0);
        let info = parse_fragment(&f).expect("fragment");
        assert_eq!(info.bytes, f.len() as u64);
        let t = info.track(1).expect("track");
        assert_eq!((t.base_dts, t.duration, t.samples), (90_000, 4_500, 3));
    }

    #[test]
    fn a_fragment_that_is_cut_anywhere_is_refused() {
        let f = fragment(1, 0, &[1500, 1500], &[100, 100], 0);
        for cut in [1, 7, 20, f.len() / 2, f.len() - 1] {
            assert!(
                parse_fragment(&f[..cut]).is_err(),
                "cut at {cut} must be refused"
            );
        }
        // an mdat that is a valid box but shorter than the samples the trun boxes announce
        let long = fragment(1, 0, &[1500], &[100], 0);
        let mut short = long.clone();
        let mdat_at = short.len() - (8 + 100);
        short.truncate(mdat_at);
        short.extend(bx(b"mdat", &[0u8; 40]));
        assert_eq!(
            parse_fragment(&short),
            Err(BoxError::Truncated("mdat shorter than the samples"))
        );
        assert_eq!(parse_fragment(&[]), Err(BoxError::NoMedia));
        // trailing garbage that is not a whole box
        let mut junk = f.clone();
        junk.extend_from_slice(&[0, 0, 0]);
        assert!(parse_fragment(&junk).is_err());
    }

    #[test]
    fn the_samples_of_a_fragment_and_a_retimed_copy_agree() {
        let f = fragment(1, 90_000, &[1500, 1500, 1500], &[10, 20, 30], 0);
        let d = fragment_detail(&f).expect("detail");
        assert_eq!(d.len(), 1);
        assert_eq!(
            d[0].samples.iter().map(|s| s.size).collect::<Vec<_>>(),
            vec![10, 20, 30]
        );
        let mut g = f.clone();
        let old = retime_fragment(&mut g, None, 5, 123_456).expect("retime");
        assert_eq!(old, 90_000);
        assert_eq!(g.len(), f.len());
        let info = parse_fragment(&g).expect("still a complete fragment");
        let t = info.track(5).expect("track id patched");
        assert_eq!((t.base_dts, t.duration, t.samples), (123_456, 4_500, 3));
        assert!(info.track(1).is_none());
    }

    #[test]
    fn a_stream_is_split_into_its_init_and_whole_fragments() {
        let init = [bx(b"ftyp", b"isom0000"), bx(b"moov", &[0u8; 16])].concat();
        let a = fragment(1, 0, &[1500], &[10], 0);
        let b = fragment(1, 1500, &[1500], &[10], 0);
        let stream = [init.clone(), a.clone(), b.clone()].concat();
        let (i, frags) = split_fragments(&stream).expect("split");
        assert_eq!(i, init);
        assert_eq!(frags, vec![a, b]);
        assert!(split_fragments(&stream[..stream.len() - 3]).is_err());
    }
}
