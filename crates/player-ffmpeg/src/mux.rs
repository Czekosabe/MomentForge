//! Packet scan and stream-copy remux (Task 013, Phase 04-A) on the same narrow FFI as the decoder backend.
//!
//! * [`Ffmpeg::scan`] reads every packet header of a file (no decoding) and returns exact integer timestamps in each stream's own time base. This is
//!   the input of the edit core's packet indexes.
//! * [`Ffmpeg::remux`] copies selected packet ranges of the scan into a new file of the SAME container family (MP4/MOV, Matroska, WebM) without
//!   re-encoding. Every timestamp is moved through exact rational time; any rounding the destination container forces (Matroska counts in ms) is
//!   counted and reported, never hidden.
//!
//! The source is only ever read. The destination path is chosen by the caller (the safe-save protocol of `edit-core::savesafe` gives a temporary path);
//! this module never decides names and never deletes anything. Opening is limited to the `file` protocol and the three container families.

#![allow(unsafe_code)]

use std::ffi::{CString, c_int};
use std::sync::Arc;

use edit_core::time::{Rounding, Time, TimeBase};

use crate::ffi::{self, Api, NOPTS, Ptr, off, rd, wr};
use crate::{Ffmpeg, Fmt, Pkt};

/// What a stream carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    /// Video.
    Video,
    /// Audio.
    Audio,
    /// Anything else (subtitles, data, attachments, …); never copied.
    Other(i32),
}

/// One packet header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawPacket {
    /// Presentation timestamp in the stream's time base, if the container states one.
    pub pts: Option<i64>,
    /// Decoding timestamp, if stated.
    pub dts: Option<i64>,
    /// Duration in the stream's time base (0 when unknown).
    pub duration: i64,
    /// Key-frame flag.
    pub key: bool,
    /// Size in bytes.
    pub size: i32,
}

/// One stream of a scan.
#[derive(Debug, Clone)]
pub struct StreamScan {
    /// Index in the container.
    pub index: i32,
    /// Kind.
    pub kind: StreamKind,
    /// Container stream/track id.
    pub id: i64,
    /// Time base (numerator, denominator).
    pub time_base: (i32, i32),
    /// Start time in the stream's time base, if stated.
    pub start_time: Option<i64>,
    /// Codec name.
    pub codec: String,
    /// Metadata of the stream (all keys the container carries).
    pub metadata: Vec<(String, String)>,
    /// Packets in demuxer order (video and audio only; empty for other kinds).
    pub packets: Vec<RawPacket>,
    /// Number of packets the demuxer delivered for streams of other kinds is not counted: they are discarded.
    pub total_packets: usize,
}

/// A whole file's packet headers.
#[derive(Debug, Clone)]
pub struct Scan {
    /// Streams in container order.
    pub streams: Vec<StreamScan>,
    /// Container-level metadata.
    pub container_metadata: Vec<(String, String)>,
    /// Name of the container family the demuxer reported (`mov,mp4,m4a,3gp,3g2,mj2`, `matroska,webm`).
    pub container: String,
}

/// Cancellation / limit failures are told apart from FFmpeg errors by this prefix.
pub const CANCELLED: &str = "cancelled";

impl Ffmpeg {
    /// Reads every packet header of `path` (demuxing only). Fails when the file cannot be read to its end, when more than `max_packets` packets
    /// arrive, or when `cancel()` turns true.
    pub fn scan(
        &self,
        path: &str,
        cancel: &dyn Fn() -> bool,
        max_packets: usize,
    ) -> Result<Scan, String> {
        let fmt = Fmt::open(&self.api, path)?;
        let api = &self.api;
        let mut streams = Vec::new();
        for i in 0..fmt.nb_streams() {
            let st = fmt.stream(i);
            // SAFETY: `st` is a valid AVStream of the open context, `par` its codec parameters, the dictionaries are owned by the stream.
            let (par, id, tb, start, meta) = unsafe {
                (
                    rd::<Ptr>(st.cast(), off::STREAM_CODECPAR),
                    rd::<i32>(st.cast(), off::STREAM_ID),
                    rd::<[i32; 2]>(st.cast(), off::STREAM_TIME_BASE),
                    rd::<i64>(st.cast(), off::STREAM_START_TIME),
                    rd::<Ptr>(st.cast(), off::STREAM_METADATA),
                )
            };
            // SAFETY: valid codec parameters of the stream.
            let (ty, cid) = unsafe {
                (
                    rd::<c_int>(par.cast(), off::PAR_CODEC_TYPE),
                    rd::<c_int>(par.cast(), off::PAR_CODEC_ID),
                )
            };
            let kind = match ty {
                ffi::MEDIA_VIDEO => StreamKind::Video,
                ffi::MEDIA_AUDIO => StreamKind::Audio,
                other => StreamKind::Other(other),
            };
            if matches!(kind, StreamKind::Other(_)) {
                // SAFETY: valid stream; the demuxer drops packets of discarded streams, so they cost nothing and cannot disturb the ordinals.
                unsafe { wr::<c_int>(st.cast(), off::STREAM_DISCARD, ffi::DISCARD_ALL) };
            }
            streams.push(StreamScan {
                index: i as i32,
                kind,
                id: i64::from(id),
                time_base: (tb[0], tb[1]),
                start_time: (start != NOPTS).then_some(start),
                codec: api.codec_name(cid),
                metadata: api.dict_all(meta),
                packets: Vec::new(),
                total_packets: 0,
            });
        }
        let pkt = Pkt::new(api)?;
        let mut total = 0usize;
        loop {
            if cancel() {
                return Err(CANCELLED.into());
            }
            // SAFETY: live context and an empty reusable packet; on success the packet references data that is released by the unref below.
            let r = unsafe { (api.av_read_frame)(fmt.p, pkt.p) };
            if r == ffi::AVERROR_EOF {
                break;
            }
            if r < 0 {
                return Err(format!("av_read_frame: {}", api.err(r)));
            }
            // SAFETY: the packet was just filled by av_read_frame; plain field reads at verified offsets.
            let (si, pts, dts, dur, flags, size) = unsafe {
                (
                    rd::<c_int>(pkt.p.cast(), off::PKT_STREAM_INDEX),
                    rd::<i64>(pkt.p.cast(), off::PKT_PTS),
                    rd::<i64>(pkt.p.cast(), off::PKT_DTS),
                    rd::<i64>(pkt.p.cast(), off::PKT_DURATION),
                    rd::<c_int>(pkt.p.cast(), off::PKT_FLAGS),
                    rd::<i32>(pkt.p.cast(), off::PKT_SIZE),
                )
            };
            // SAFETY: releases the data the packet references; the packet struct stays valid for the next read.
            unsafe { (api.av_packet_unref)(pkt.p) };
            total += 1;
            if total > max_packets {
                return Err(format!(
                    "more than {max_packets} packets: the file is too large to index"
                ));
            }
            let Some(s) = usize::try_from(si).ok().and_then(|i| streams.get_mut(i)) else {
                return Err(format!("packet of unknown stream {si}"));
            };
            s.total_packets += 1;
            if !matches!(s.kind, StreamKind::Other(_)) {
                s.packets.push(RawPacket {
                    pts: (pts != NOPTS).then_some(pts),
                    dts: (dts != NOPTS).then_some(dts),
                    duration: dur.max(0),
                    key: flags & ffi::PKT_KEY != 0,
                    size,
                });
            }
        }
        // SAFETY: live context; the dictionary belongs to it.
        let meta: Ptr = unsafe { rd(fmt.p.cast(), off::FMT_METADATA) };
        Ok(Scan {
            streams,
            container_metadata: api.dict_all(meta),
            container: fmt.format_name(),
        })
    }
}

/// Metadata keys copied to the output streams. Everything else is reported as omitted; names written by the muxer itself are "recomputed".
/// In MP4 the name a recorder gives a track lives in `name` (or in `handler_name`); in Matroska in `title`. A generic handler name (what muxers write
/// when nobody named the track) is not copied.
pub const COPIED_STREAM_TAGS: [&str; 4] = ["language", "title", "name", "handler_name"];

/// Handler names that carry no information (the muxer writes them itself).
#[must_use]
pub fn is_generic_handler_name(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "" | "soundhandler"
            | "audiohandler"
            | "videohandler"
            | "core media audio"
            | "core media video"
    )
}

/// Things the muxer writes by itself, whatever the source said.
pub const RECOMPUTED: [&str; 6] = [
    "container and stream durations",
    "bit rates",
    "track time scales and edit lists",
    "handler names",
    "encoder tag",
    "creation/modification times",
];

/// Packets of one source stream copied into one segment.
#[derive(Debug, Clone)]
pub struct StreamCopy {
    /// Source stream index (ordinals count the packets of this stream in demuxer order, as in the scan).
    pub src_stream: i32,
    /// First packet copied (ordinal) and one past the last.
    pub first: usize,
    /// One past the last packet copied.
    pub end: usize,
    /// Expected PTS of packet `first` (a guard that the scan and this pass saw the same file).
    pub expect_first_pts: Option<i64>,
}

/// One segment of the output.
#[derive(Debug, Clone)]
pub struct SegmentSpec {
    /// `output time = source time + shift` for every stream of the segment.
    pub shift: Time,
    /// Copies; the streams are the output streams in the order of [`RemuxJob::streams`].
    pub copies: Vec<StreamCopy>,
}

/// A remux job.
#[derive(Debug, Clone)]
pub struct RemuxJob {
    /// Source file.
    pub input: String,
    /// Destination file: a temporary path the caller created (its content is replaced).
    pub output: String,
    /// Output container: `mp4`, `matroska` or `webm`.
    pub format: String,
    /// Source stream indices of the output streams, in output order.
    pub streams: Vec<i32>,
    /// Segments in output order.
    pub segments: Vec<SegmentSpec>,
}

/// What was done with the metadata of one stream or of the container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaReport {
    /// Output stream index (`None` = container level).
    pub stream: Option<usize>,
    /// Keys copied.
    pub transferred: Vec<String>,
    /// Keys not copied.
    pub omitted: Vec<String>,
}

/// Result of a remux.
#[derive(Debug, Clone)]
pub struct RemuxReport {
    /// Packets written per output stream.
    pub packets: Vec<usize>,
    /// Timestamps that the destination time base could not hold exactly (rounded to the nearest tick).
    pub inexact_timestamps: u64,
    /// Largest rounding error in nanoseconds.
    pub max_rounding_error_ns: i128,
    /// Metadata transferred / omitted.
    pub metadata: Vec<MetaReport>,
    /// Output time base of every output stream after the header was written.
    pub out_time_bases: Vec<(i32, i32)>,
}

/// An output context that is cleaned up on every path.
struct OutCtx {
    api: Arc<Api>,
    p: Ptr,
    io_open: bool,
}

impl OutCtx {
    fn pb(&self) -> *mut Ptr {
        // SAFETY: `p` is a live AVFormatContext; the field is read by address only (not dereferenced here).
        unsafe { self.p.cast::<u8>().add(off::FMT_PB).cast::<Ptr>() }
    }
}

impl Drop for OutCtx {
    fn drop(&mut self) {
        if self.io_open {
            // SAFETY: closes the AVIOContext opened by avio_open2 exactly once and nulls the field.
            unsafe { (self.api.avio_closep)(self.pb()) };
        }
        if !self.p.is_null() {
            // SAFETY: frees the context allocated by avformat_alloc_output_context2 exactly once (its streams go with it).
            unsafe { (self.api.avformat_free_context)(self.p) };
        }
    }
}

impl Fmt {
    /// Name of the demuxer that opened the file (`mov,mp4,m4a,3gp,3g2,mj2`, `matroska,webm`).
    pub(crate) fn format_name(&self) -> String {
        // SAFETY: live input context; `iformat` points to a static AVInputFormat whose first field is the NUL-terminated name.
        unsafe {
            let f: Ptr = rd(self.p.cast(), off::FMT_IFORMAT);
            if f.is_null() {
                return String::new();
            }
            ffi::cstr(rd::<*const std::ffi::c_char>(f.cast(), off::IFMT_NAME))
        }
    }
}

fn tb_of(t: (i32, i32)) -> Result<TimeBase, String> {
    let (n, d) = (
        u32::try_from(t.0).map_err(|_| "negative time base")?,
        u32::try_from(t.1).map_err(|_| "negative time base")?,
    );
    TimeBase::new(n, d).map_err(|e| format!("time base {}/{}: {e}", t.0, t.1))
}

fn gcd_u64(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd_u64(b, a % b) }
}

fn lcm_u64(a: u64, b: u64) -> u64 {
    (a / gcd_u64(a, b)).saturating_mul(b)
}

fn container_family(name: &str) -> Option<&'static str> {
    if name.split(',').any(|n| n == "mov" || n == "mp4") {
        Some("mp4")
    } else if name.split(',').any(|n| n == "matroska") {
        Some("matroska")
    } else {
        None
    }
}

impl Ffmpeg {
    /// Copies the packets named by `job` into `job.output` without re-encoding. `progress` gets the fraction of the planned packets done;
    /// `cancel` is polled before every packet.
    pub fn remux(
        &self,
        job: &RemuxJob,
        cancel: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(f32),
    ) -> Result<RemuxReport, String> {
        let api = &self.api;
        if !matches!(job.format.as_str(), "mp4" | "matroska" | "webm") {
            return Err(format!("unsupported output container '{}'", job.format));
        }
        let fmt = Fmt::open(api, &job.input)?;
        if container_family(&fmt.format_name()).is_none() {
            return Err(format!(
                "unsupported input container '{}'",
                fmt.format_name()
            ));
        }
        let nb = fmt.nb_streams();
        for s in &job.streams {
            if usize::try_from(*s).ok().is_none_or(|i| i >= nb) {
                return Err(format!("source has no stream {s}"));
            }
        }
        if job
            .segments
            .iter()
            .any(|s| s.copies.len() != job.streams.len())
        {
            return Err("internal: a segment does not list every output stream".into());
        }
        // drop everything we do not copy at the demuxer
        for i in 0..nb {
            if !job.streams.contains(&(i as i32)) {
                // SAFETY: valid stream of the open context.
                unsafe { wr::<c_int>(fmt.stream(i).cast(), off::STREAM_DISCARD, ffi::DISCARD_ALL) };
            }
        }

        // ---- output context ----
        let fname = CString::new(job.output.as_str()).map_err(|_| "path contains NUL")?;
        let fmt_name = CString::new(job.format.as_str()).map_err(|_| "bad format name")?;
        let mut octx = OutCtx {
            api: Arc::clone(api),
            p: std::ptr::null_mut(),
            io_open: false,
        };
        // SAFETY: valid out-pointer; no output-format object, an explicit format name (the temporary file name has no usable extension) and a path.
        let r = unsafe {
            (api.avformat_alloc_output_context2)(
                &mut octx.p,
                std::ptr::null_mut(),
                fmt_name.as_ptr(),
                fname.as_ptr(),
            )
        };
        if r < 0 || octx.p.is_null() {
            octx.p = std::ptr::null_mut();
            return Err(format!("avformat_alloc_output_context2: {}", api.err(r)));
        }
        let mut meta = Vec::new();
        for (oi, &si) in job.streams.iter().enumerate() {
            let ist = fmt.stream(si as usize);
            // SAFETY: valid output context; a NULL codec creates a stream for stream copy.
            let ost = unsafe { (api.avformat_new_stream)(octx.p, std::ptr::null_mut()) };
            if ost.is_null() {
                return Err("avformat_new_stream failed".into());
            }
            // SAFETY: both streams are valid; `codecpar` of both are owned by their streams; the copy duplicates extradata.
            let r = unsafe {
                let ipar: Ptr = rd(ist.cast(), off::STREAM_CODECPAR);
                let opar: Ptr = rd(ost.cast(), off::STREAM_CODECPAR);
                (api.avcodec_parameters_copy)(opar, ipar)
            };
            if r < 0 {
                return Err(format!("avcodec_parameters_copy: {}", api.err(r)));
            }
            // SAFETY: valid streams; plain field copies at verified offsets (time base, frame rate); the muxer may change the time base in write_header.
            unsafe {
                let tb: [i32; 2] = rd(ist.cast(), off::STREAM_TIME_BASE);
                wr(ost.cast(), off::STREAM_TIME_BASE, tb);
                let fr: [i32; 2] = rd(ist.cast(), off::STREAM_AVG_FRAME_RATE);
                wr(ost.cast(), off::STREAM_AVG_FRAME_RATE, fr);
            }
            // metadata allow-list
            // SAFETY: the dictionary pointer is owned by the stream.
            let imeta: Ptr = unsafe { rd(ist.cast(), off::STREAM_METADATA) };
            let mut rep = MetaReport {
                stream: Some(oi),
                transferred: Vec::new(),
                omitted: Vec::new(),
            };
            for (k, v) in api.dict_all(imeta) {
                let copy = COPIED_STREAM_TAGS.contains(&k.as_str())
                    && !(k == "language" && v == "und")
                    && !(k == "handler_name" && is_generic_handler_name(&v));
                if copy {
                    // the MP4 demuxer reports a track name as `name`, the muxers take it as `title`
                    let out_key = if k == "name" { "title" } else { k.as_str() };
                    let (kk, vv) = (
                        CString::new(out_key).unwrap_or_default(),
                        CString::new(v.as_str()).unwrap_or_default(),
                    );
                    // SAFETY: address of the `metadata` field of the output stream, a valid `AVDictionary**`; key/value are copied.
                    let r = unsafe {
                        (api.av_dict_set)(
                            ost.cast::<u8>().add(off::STREAM_METADATA).cast::<Ptr>(),
                            kk.as_ptr(),
                            vv.as_ptr(),
                            0,
                        )
                    };
                    if r < 0 {
                        return Err(format!("av_dict_set: {}", api.err(r)));
                    }
                    rep.transferred.push(k);
                } else {
                    rep.omitted.push(k);
                }
            }
            meta.push(rep);
        }
        // container-level metadata is never copied (recorders put private data there, e.g. vendor tags); it is listed as omitted
        // SAFETY: the dictionary belongs to the open input context.
        let cmeta: Ptr = unsafe { rd(fmt.p.cast(), off::FMT_METADATA) };
        meta.push(MetaReport {
            stream: None,
            transferred: Vec::new(),
            omitted: api.dict_all(cmeta).into_iter().map(|(k, _)| k).collect(),
        });

        // ---- open the file (local file protocol only) and write the header ----
        let mut io_opts: Ptr = std::ptr::null_mut();
        let (pk, pv) = (
            CString::new("protocol_whitelist").unwrap_or_default(),
            CString::new("file").unwrap_or_default(),
        );
        // SAFETY: valid out-pointer to a null dictionary; key and value are NUL-terminated and copied.
        unsafe { (api.av_dict_set)(&mut io_opts, pk.as_ptr(), pv.as_ptr(), 0) };
        // SAFETY: the field address is a valid `AVIOContext**` of the live output context; the path is NUL-terminated; no interrupt callback.
        let r = unsafe {
            (api.avio_open2)(
                octx.pb(),
                fname.as_ptr(),
                ffi::AVIO_WRITE,
                std::ptr::null_mut(),
                &mut io_opts,
            )
        };
        // SAFETY: frees what avio_open2 did not consume.
        unsafe { (api.av_dict_free)(&mut io_opts) };
        if r < 0 {
            return Err(format!("avio_open2: {}", api.err(r)));
        }
        octx.io_open = true;
        // MP4 writes the delay of a track that starts later than the others (an audio track that begins after the first video frame) as an edit list
        // in the MOVIE time scale, which defaults to 1000 (whole milliseconds): the offset would silently be rounded. The movie time scale is therefore
        // set to the least common multiple of the stream time scales, so every offset stays exact. If that does not fit, the default stays and the
        // read-back verification reports the difference instead of the file being published.
        let mut hdr_opts: Ptr = std::ptr::null_mut();
        if job.format == "mp4" {
            let mut l: u64 = 1;
            for t in job.streams.iter().map(|&s| {
                // SAFETY: valid input stream.
                let tb: [i32; 2] =
                    unsafe { rd(fmt.stream(s as usize).cast(), off::STREAM_TIME_BASE) };
                u64::try_from(tb[1]).unwrap_or(0)
            }) {
                l = lcm_u64(l, t.max(1));
            }
            if l <= u64::from(i32::MAX as u32) {
                let (k, v) = (
                    CString::new("movie_timescale").unwrap_or_default(),
                    CString::new(l.to_string()).unwrap_or_default(),
                );
                // SAFETY: valid out-pointer to a null dictionary; key and value are NUL-terminated and copied.
                unsafe { (api.av_dict_set)(&mut hdr_opts, k.as_ptr(), v.as_ptr(), 0) };
            }
        }
        // SAFETY: live output context with its streams configured; `hdr_opts` is null or a valid dictionary; the muxer consumes the entries it knows.
        let r = unsafe { (api.avformat_write_header)(octx.p, &mut hdr_opts) };
        // SAFETY: frees the entries the muxer did not consume.
        unsafe { (api.av_dict_free)(&mut hdr_opts) };
        if r < 0 {
            return Err(format!("avformat_write_header: {}", api.err(r)));
        }
        // the muxer may have chosen its own time bases
        let mut out_tbs = Vec::new();
        for oi in 0..job.streams.len() {
            // SAFETY: `streams` of the output context is an array of `nb_streams` valid pointers.
            let tb: [i32; 2] = unsafe {
                let arr: *const Ptr = rd(octx.p.cast(), off::FMT_STREAMS);
                rd(arr.add(oi).read().cast(), off::STREAM_TIME_BASE)
            };
            out_tbs.push(tb);
        }
        let in_tbs: Vec<(i32, i32)> = job
            .streams
            .iter()
            .map(|&s| {
                // SAFETY: valid input stream.
                let tb: [i32; 2] =
                    unsafe { rd(fmt.stream(s as usize).cast(), off::STREAM_TIME_BASE) };
                (tb[0], tb[1])
            })
            .collect();

        // ---- plan lookups: per output stream, ordered (first, end, segment, expected pts) ----
        struct Run {
            first: usize,
            end: usize,
            seg: usize,
            expect: Option<i64>,
        }
        let mut runs: Vec<Vec<Run>> = (0..job.streams.len()).map(|_| Vec::new()).collect();
        let mut planned = 0usize;
        for (si, seg) in job.segments.iter().enumerate() {
            for (oi, c) in seg.copies.iter().enumerate() {
                if c.src_stream != job.streams[oi] || c.end < c.first {
                    return Err("internal: inconsistent remux job".into());
                }
                if c.end > c.first {
                    planned += c.end - c.first;
                    runs[oi].push(Run {
                        first: c.first,
                        end: c.end,
                        seg: si,
                        expect: c.expect_first_pts,
                    });
                }
            }
        }
        for r in &mut runs {
            r.sort_by_key(|x| x.first);
            if r.windows(2).any(|w| w[0].end > w[1].first) {
                return Err("internal: overlapping packet runs".into());
            }
        }
        let mut ordinal = vec![0usize; nb];
        let mut cursor = vec![0usize; job.streams.len()];
        let mut written = vec![0usize; job.streams.len()];
        let mut inexact = 0u64;
        let mut max_err: i128 = 0;
        let pkt = Pkt::new(api)?;
        let mut done = 0usize;
        progress(0.0);
        while done < planned {
            if cancel() {
                return Err(CANCELLED.into());
            }
            // SAFETY: live input context and an empty reusable packet.
            let r = unsafe { (api.av_read_frame)(fmt.p, pkt.p) };
            if r == ffi::AVERROR_EOF {
                return Err(format!(
                    "the source ended before the planned packets ({done} of {planned}); it changed since it was scanned"
                ));
            }
            if r < 0 {
                return Err(format!("av_read_frame: {}", api.err(r)));
            }
            // SAFETY: packet just filled by av_read_frame.
            let (si, pts, dts, dur) = unsafe {
                (
                    rd::<c_int>(pkt.p.cast(), off::PKT_STREAM_INDEX),
                    rd::<i64>(pkt.p.cast(), off::PKT_PTS),
                    rd::<i64>(pkt.p.cast(), off::PKT_DTS),
                    rd::<i64>(pkt.p.cast(), off::PKT_DURATION),
                )
            };
            let Some(oi) = job.streams.iter().position(|&s| s == si) else {
                // SAFETY: releases the data of a packet we do not copy.
                unsafe { (api.av_packet_unref)(pkt.p) };
                continue;
            };
            let n = ordinal[si as usize];
            ordinal[si as usize] += 1;
            while cursor[oi] < runs[oi].len() && n >= runs[oi][cursor[oi]].end {
                cursor[oi] += 1;
            }
            let run = runs[oi].get(cursor[oi]).filter(|r| n >= r.first);
            let Some(run) = run else {
                // SAFETY: releases the data of a packet outside every run.
                unsafe { (api.av_packet_unref)(pkt.p) };
                continue;
            };
            if n == run.first && run.expect.is_some() && run.expect != (pts != NOPTS).then_some(pts)
            {
                return Err(format!(
                    "stream {si}: packet {n} has pts {:?}, the scan said {:?}; the file changed or the demuxer is not deterministic",
                    (pts != NOPTS).then_some(pts),
                    run.expect
                ));
            }
            let shift = job.segments[run.seg].shift;
            let itb = tb_of(in_tbs[oi])?;
            let otb = tb_of((out_tbs[oi][0], out_tbs[oi][1]))?;
            let mut conv = |ticks: i64| -> Result<i64, String> {
                let t = Time::from_ticks(ticks, itb)
                    .checked_add(shift)
                    .ok_or("time overflow")?;
                let out = t
                    .to_ticks(otb, Rounding::Nearest)
                    .map_err(|e| e.to_string())?;
                let back = Time::from_ticks(out, otb);
                if back != t {
                    inexact += 1;
                    let e = back
                        .checked_sub(t)
                        .and_then(|d| d.abs())
                        .ok_or("time overflow")?;
                    let ns = e
                        .to_ticks(
                            TimeBase::new(1, 1_000_000_000).map_err(|e| e.to_string())?,
                            Rounding::Ceil,
                        )
                        .map_err(|e| e.to_string())?;
                    max_err = max_err.max(i128::from(ns));
                }
                Ok(out)
            };
            let o_pts = if pts == NOPTS { NOPTS } else { conv(pts)? };
            let o_dts = if dts == NOPTS { NOPTS } else { conv(dts)? };
            let o_dur = if dur > 0 {
                // a duration is a length, not a position: converted without the shift
                let t = Time::from_ticks(dur, itb);
                t.to_ticks(otb, Rounding::Nearest)
                    .map_err(|e| e.to_string())?
            } else {
                0
            };
            // SAFETY: the packet is ours (just read) and exclusively accessed; plain field writes at verified offsets. `pos` -1 = unknown.
            unsafe {
                wr::<c_int>(pkt.p.cast(), off::PKT_STREAM_INDEX, oi as c_int);
                wr::<i64>(pkt.p.cast(), off::PKT_PTS, o_pts);
                wr::<i64>(pkt.p.cast(), off::PKT_DTS, o_dts);
                wr::<i64>(pkt.p.cast(), off::PKT_DURATION, o_dur);
                wr::<i64>(pkt.p.cast(), off::PKT_POS, -1);
            }
            // SAFETY: live output context with the header written; the packet's data reference is consumed (unreferenced) by the call, also on failure.
            let r = unsafe { (api.av_interleaved_write_frame)(octx.p, pkt.p) };
            if r < 0 {
                return Err(format!("av_interleaved_write_frame: {}", api.err(r)));
            }
            written[oi] += 1;
            done += 1;
            if done.is_multiple_of(256) {
                progress(done as f32 / planned as f32);
            }
        }
        // SAFETY: live output context; every packet was written; flushes the interleaving queue and writes the index.
        let r = unsafe { (api.av_write_trailer)(octx.p) };
        if r < 0 {
            return Err(format!("av_write_trailer: {}", api.err(r)));
        }
        // SAFETY: closes the file (flushing buffered data) and reports a failure of the final flush.
        let r = unsafe { (api.avio_closep)(octx.pb()) };
        octx.io_open = false;
        if r < 0 {
            return Err(format!("closing the output: {}", api.err(r)));
        }
        progress(1.0);
        Ok(RemuxReport {
            packets: written,
            inexact_timestamps: inexact,
            max_rounding_error_ns: max_err,
            metadata: meta,
            out_time_bases: out_tbs.into_iter().map(|t| (t[0], t[1])).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lcm_of_the_time_scales_of_a_recording() {
        assert_eq!(lcm_u64(15360, 48000), 384_000);
        assert_eq!(lcm_u64(lcm_u64(15360, 48000), 44100), 384_000 * 147);
        assert_eq!(lcm_u64(1, 1000), 1000);
        assert_eq!(
            lcm_u64(u64::MAX, 2),
            u64::MAX,
            "saturates instead of wrapping"
        );
    }
}
