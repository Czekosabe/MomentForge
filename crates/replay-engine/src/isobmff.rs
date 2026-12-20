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

fn parse_traf(payload: &[u8]) -> Result<(TrackFragment, u64), BoxError> {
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
        u64::from(v)
    } else {
        0
    };
    let default_size = if flags & 0x10 != 0 {
        u64::from(be32(tfhd.payload, at).ok_or(BoxError::Truncated("tfhd default size"))?)
    } else {
        0
    };
    let tfdt = find(&inner, b"tfdt").ok_or(BoxError::Malformed("no tfdt"))?;
    let base_dts = match tfdt.payload.first() {
        Some(1) => be64(tfdt.payload, 4),
        _ => be32(tfdt.payload, 4).map(u64::from),
    }
    .ok_or(BoxError::Truncated("tfdt"))?;
    let mut duration = 0u64;
    let mut samples = 0u32;
    let mut bytes = 0u64;
    let mut starts_with_sync = false;
    let mut first = true;
    for trun in inner.iter().filter(|x| &x.kind == b"trun") {
        let p = trun.payload;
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
            let mut dur = default_duration;
            let mut size = default_size;
            let mut sflags: Option<u32> = None;
            if tflags & 0x100 != 0 {
                dur = u64::from(be32(p, off).ok_or(BoxError::Truncated("trun duration"))?);
                off += 4;
            }
            if tflags & 0x200 != 0 {
                size = u64::from(be32(p, off).ok_or(BoxError::Truncated("trun size"))?);
                off += 4;
            }
            if tflags & 0x400 != 0 {
                sflags = Some(be32(p, off).ok_or(BoxError::Truncated("trun flags"))?);
                off += 4;
            }
            if tflags & 0x800 != 0 {
                off += 4;
            }
            if first && i == 0 {
                let f = sflags.or(first_flags).unwrap_or(0);
                // bit 16 = sample_is_non_sync_sample
                starts_with_sync = f & 0x0001_0000 == 0;
                first = false;
            }
            duration += dur;
            bytes += size;
        }
        samples += count as u32;
    }
    if samples == 0 {
        return Err(BoxError::Malformed("empty trun"));
    }
    Ok((
        TrackFragment {
            track_id,
            base_dts,
            duration,
            samples,
            starts_with_sync,
        },
        bytes,
    ))
}

#[cfg(test)]
mod tests {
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
}
