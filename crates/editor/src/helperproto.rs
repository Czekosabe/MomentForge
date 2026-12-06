//! Text protocol between the editor and its media helper process (`mf-mediahelper`, FFI-ISO-01, ADR 0035).
//!
//! The helper opens the (untrusted) source file with the FFmpeg libraries and writes what it found as lines on its standard output; the editor reads the
//! lines. Every string that comes from a file (codec names, tags, paths) is hex-encoded, so that no content can inject a line or a field. Everything the
//! reader accepts is bounded: counts are checked against what the lines really contain and a missing `END` line means the helper did not finish (the result
//! is refused, never used partially).
//!
//! ```text
//! SCAN1 <container-hex>
//! STREAM <index> <v|a|o:N> <id> <tb-num> <tb-den> <start|-> <codec-hex> <total-packets> <packet-lines>
//! SM <key-hex> <value-hex>                   (metadata of the current stream)
//! P <pts|-> <dts|-> <duration> <key 0|1> <size>   (one packet of the current stream)
//! CM <key-hex> <value-hex>                   (container metadata)
//! END
//! ```
//!
//! A remux job travels the other way, as a small text file named on the command line (it can hold thousands of copies):
//!
//! ```text
//! JOB1
//! INPUT <hex>
//! OUTPUT <hex>
//! FORMAT <mp4|matroska|webm>
//! STREAMS <n> <index>...
//! SEG <shift-num> <shift-den> <copies>
//! COPY <src-stream> <first> <end> <expect-pts|->
//! ```
//!
//! and the helper answers with `PROG <fraction>` lines, then `RPT ...` lines and `DONE`; a failure is one `ERR <hex message>` line.

use edit_core::time::Time;
use player_ffmpeg::mux::{
    MetaReport, RawPacket, RemuxJob, RemuxReport, Scan, SegmentSpec, StreamCopy, StreamKind,
    StreamScan,
};

/// Strings over this many bytes are refused (a tag of a file is not a document).
pub const MAX_STRING_BYTES: usize = 64 * 1024;
/// Streams over this number are refused.
pub const MAX_STREAMS: usize = 1024;
/// Metadata entries per stream / container over this number are refused.
pub const MAX_META_ENTRIES: usize = 4096;

/// Lower-case hexadecimal of `s`.
#[must_use]
pub fn hex(s: &str) -> String {
    use std::fmt::Write as _;
    let mut o = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        let _ = write!(o, "{b:02x}");
    }
    o
}

/// Inverse of [`hex`]; refuses odd lengths, non-hex digits, invalid UTF-8 and over-long strings.
pub fn unhex(h: &str) -> Result<String, String> {
    if !h.len().is_multiple_of(2) || h.len() > MAX_STRING_BYTES * 2 {
        return Err("bad string field".into());
    }
    let mut bytes = Vec::with_capacity(h.len() / 2);
    for i in (0..h.len()).step_by(2) {
        let pair = h.get(i..i + 2).ok_or("bad string field")?;
        bytes.push(u8::from_str_radix(pair, 16).map_err(|_| "bad string field")?);
    }
    String::from_utf8(bytes).map_err(|_| "string is not UTF-8".to_string())
}

fn opt(v: Option<i64>) -> String {
    v.map_or("-".to_string(), |x| x.to_string())
}

fn unopt(s: &str) -> Result<Option<i64>, String> {
    if s == "-" {
        Ok(None)
    } else {
        s.parse().map(Some).map_err(|_| format!("bad number '{s}'"))
    }
}

fn num<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.parse().map_err(|_| format!("bad number '{s}'"))
}

/// The scan as lines (what the helper prints).
#[must_use]
pub fn scan_to_lines(scan: &Scan) -> Vec<String> {
    let mut out = vec![format!("SCAN1 {}", hex(&scan.container))];
    for s in &scan.streams {
        let kind = match s.kind {
            StreamKind::Video => "v".to_string(),
            StreamKind::Audio => "a".to_string(),
            StreamKind::Other(n) => format!("o:{n}"),
        };
        out.push(format!(
            "STREAM {} {} {} {} {} {} {} {} {}",
            s.index,
            kind,
            s.id,
            s.time_base.0,
            s.time_base.1,
            opt(s.start_time),
            hex(&s.codec),
            s.total_packets,
            s.packets.len()
        ));
        for (k, v) in &s.metadata {
            out.push(format!("SM {} {}", hex(k), hex(v)));
        }
        for p in &s.packets {
            out.push(format!(
                "P {} {} {} {} {}",
                opt(p.pts),
                opt(p.dts),
                p.duration,
                u8::from(p.key),
                p.size
            ));
        }
    }
    for (k, v) in &scan.container_metadata {
        out.push(format!("CM {} {}", hex(k), hex(v)));
    }
    out.push("END".into());
    out
}

/// Incremental reader of the scan lines.
#[derive(Debug, Default)]
pub struct ScanReader {
    container: Option<String>,
    streams: Vec<StreamScan>,
    expect_packets: usize,
    container_meta: Vec<(String, String)>,
    ended: bool,
    max_packets: usize,
    packets_total: usize,
}

impl ScanReader {
    /// A reader that refuses more than `max_packets` packets in all.
    #[must_use]
    pub fn new(max_packets: usize) -> Self {
        ScanReader {
            max_packets,
            ..Self::default()
        }
    }

    /// Takes one line.
    pub fn line(&mut self, l: &str) -> Result<(), String> {
        if self.ended {
            return Err("output after END".into());
        }
        let mut it = l.split(' ');
        let tag = it.next().unwrap_or("");
        let f: Vec<&str> = it.collect();
        match (tag, f.as_slice()) {
            ("SCAN1", [c]) if self.container.is_none() => self.container = Some(unhex(c)?),
            ("STREAM", [index, kind, id, tbn, tbd, start, codec, total, plines]) => {
                if self.container.is_none() {
                    return Err("STREAM before SCAN1".into());
                }
                if let Some(last) = self.streams.last()
                    && last.packets.len() != self.expect_packets
                {
                    return Err("a stream has fewer packet lines than it announced".into());
                }
                if self.streams.len() >= MAX_STREAMS {
                    return Err("too many streams".into());
                }
                let kind = match *kind {
                    "v" => StreamKind::Video,
                    "a" => StreamKind::Audio,
                    k => StreamKind::Other(
                        k.strip_prefix("o:")
                            .ok_or("bad stream kind")?
                            .parse()
                            .map_err(|_| "bad stream kind")?,
                    ),
                };
                self.expect_packets = num(plines)?;
                if self.packets_total.saturating_add(self.expect_packets) > self.max_packets {
                    return Err("more packets than the editor accepts".into());
                }
                self.streams.push(StreamScan {
                    index: num(index)?,
                    kind,
                    id: num(id)?,
                    time_base: (num(tbn)?, num(tbd)?),
                    start_time: unopt(start)?,
                    codec: unhex(codec)?,
                    metadata: Vec::new(),
                    packets: Vec::new(),
                    total_packets: num(total)?,
                });
            }
            ("SM", [k, v]) => {
                let s = self.streams.last_mut().ok_or("SM before STREAM")?;
                if s.metadata.len() >= MAX_META_ENTRIES {
                    return Err("too many metadata entries".into());
                }
                s.metadata.push((unhex(k)?, unhex(v)?));
            }
            ("P", [pts, dts, dur, key, size]) => {
                let s = self.streams.last_mut().ok_or("P before STREAM")?;
                if s.packets.len() >= self.expect_packets {
                    return Err("more packet lines than announced".into());
                }
                s.packets.push(RawPacket {
                    pts: unopt(pts)?,
                    dts: unopt(dts)?,
                    duration: num(dur)?,
                    key: match *key {
                        "0" => false,
                        "1" => true,
                        _ => return Err("bad key flag".into()),
                    },
                    size: num(size)?,
                });
                self.packets_total += 1;
            }
            ("CM", [k, v]) => {
                if self.container_meta.len() >= MAX_META_ENTRIES {
                    return Err("too many metadata entries".into());
                }
                self.container_meta.push((unhex(k)?, unhex(v)?));
            }
            ("END", []) => {
                if let Some(last) = self.streams.last()
                    && last.packets.len() != self.expect_packets
                {
                    return Err("a stream has fewer packet lines than it announced".into());
                }
                self.ended = true;
            }
            _ => {
                return Err(format!(
                    "unexpected line '{}'",
                    l.chars().take(40).collect::<String>()
                ));
            }
        }
        Ok(())
    }

    /// The scan, when the helper finished (`END` seen).
    pub fn finish(self) -> Result<Scan, String> {
        if !self.ended {
            return Err("the helper ended without finishing the scan".into());
        }
        Ok(Scan {
            streams: self.streams,
            container_metadata: self.container_meta,
            container: self.container.ok_or("no SCAN1 line")?,
        })
    }
}

/// The job as the text of the job file.
#[must_use]
pub fn job_to_text(j: &RemuxJob) -> String {
    let mut o = String::from("JOB1\n");
    o.push_str(&format!(
        "INPUT {}\nOUTPUT {}\nFORMAT {}\n",
        hex(&j.input),
        hex(&j.output),
        j.format
    ));
    o.push_str(&format!("STREAMS {}", j.streams.len()));
    for s in &j.streams {
        o.push_str(&format!(" {s}"));
    }
    o.push('\n');
    for seg in &j.segments {
        o.push_str(&format!(
            "SEG {} {} {}\n",
            seg.shift.numer(),
            seg.shift.denom(),
            seg.copies.len()
        ));
        for c in &seg.copies {
            o.push_str(&format!(
                "COPY {} {} {} {}\n",
                c.src_stream,
                c.first,
                c.end,
                opt(c.expect_first_pts)
            ));
        }
    }
    o
}

/// Largest job file the helper reads.
pub const MAX_JOB_BYTES: u64 = 64 * 1024 * 1024;

/// Reads a job file's text.
pub fn job_from_text(t: &str) -> Result<RemuxJob, String> {
    let mut lines = t.lines();
    if lines.next() != Some("JOB1") {
        return Err("not a job file".into());
    }
    let mut input = None;
    let mut output = None;
    let mut format = None;
    let mut streams = None;
    let mut segments: Vec<SegmentSpec> = Vec::new();
    let mut want_copies = 0usize;
    for l in lines {
        let f: Vec<&str> = l.split(' ').collect();
        match f.as_slice() {
            ["INPUT", h] => input = Some(unhex(h)?),
            ["OUTPUT", h] => output = Some(unhex(h)?),
            ["FORMAT", n] => format = Some((*n).to_string()),
            ["STREAMS", n, rest @ ..] => {
                let n: usize = num(n)?;
                if rest.len() != n || n > MAX_STREAMS {
                    return Err("bad STREAMS line".into());
                }
                streams = Some(
                    rest.iter()
                        .map(|s| num::<i32>(s))
                        .collect::<Result<Vec<_>, _>>()?,
                );
            }
            ["SEG", n, d, c] => {
                if want_copies != 0 {
                    return Err("a segment has fewer copies than announced".into());
                }
                let shift = Time::new(num(n)?, num(d)?).map_err(|e| e.to_string())?;
                want_copies = num(c)?;
                segments.push(SegmentSpec {
                    shift,
                    copies: Vec::new(),
                });
            }
            ["COPY", s, a, b, e] => {
                let seg = segments.last_mut().ok_or("COPY before SEG")?;
                if want_copies == 0 {
                    return Err("more copies than announced".into());
                }
                want_copies -= 1;
                seg.copies.push(StreamCopy {
                    src_stream: num(s)?,
                    first: num(a)?,
                    end: num(b)?,
                    expect_first_pts: unopt(e)?,
                });
            }
            _ => {
                return Err(format!(
                    "unexpected job line '{}'",
                    l.chars().take(40).collect::<String>()
                ));
            }
        }
    }
    if want_copies != 0 {
        return Err("a segment has fewer copies than announced".into());
    }
    Ok(RemuxJob {
        input: input.ok_or("no INPUT")?,
        output: output.ok_or("no OUTPUT")?,
        format: format.ok_or("no FORMAT")?,
        streams: streams.ok_or("no STREAMS")?,
        segments,
    })
}

/// The report as lines.
#[must_use]
pub fn report_to_lines(r: &RemuxReport) -> Vec<String> {
    let mut out = Vec::new();
    let mut p = format!("RPT packets {}", r.packets.len());
    for n in &r.packets {
        p.push_str(&format!(" {n}"));
    }
    out.push(p);
    out.push(format!(
        "RPT inexact {} {}",
        r.inexact_timestamps, r.max_rounding_error_ns
    ));
    let mut t = format!("RPT tb {}", r.out_time_bases.len());
    for (n, d) in &r.out_time_bases {
        t.push_str(&format!(" {n} {d}"));
    }
    out.push(t);
    for m in &r.metadata {
        let mut l = format!(
            "RPT meta {} {}",
            m.stream.map_or("-".to_string(), |s| s.to_string()),
            m.transferred.len()
        );
        for k in &m.transferred {
            l.push_str(&format!(" {}", hex(k)));
        }
        l.push_str(&format!(" {}", m.omitted.len()));
        for k in &m.omitted {
            l.push_str(&format!(" {}", hex(k)));
        }
        out.push(l);
    }
    out.push("DONE".into());
    out
}

/// What the runner collects from the helper's answer.
#[derive(Debug, Default)]
pub struct ReportReader {
    packets: Option<Vec<usize>>,
    inexact: Option<(u64, i128)>,
    tb: Option<Vec<(i32, i32)>>,
    meta: Vec<MetaReport>,
    done: bool,
    /// Last `PROG` fraction.
    pub progress: f32,
    /// The helper's own error message, if it sent one.
    pub error: Option<String>,
}

impl ReportReader {
    /// Takes one line.
    pub fn line(&mut self, l: &str) -> Result<(), String> {
        if self.done {
            return Err("output after DONE".into());
        }
        let f: Vec<&str> = l.split(' ').collect();
        match f.as_slice() {
            ["PROG", x] => self.progress = num::<f32>(x)?.clamp(0.0, 1.0),
            ["ERR", h] => self.error = Some(unhex(h)?),
            ["RPT", "packets", n, rest @ ..] => {
                let n: usize = num(n)?;
                if rest.len() != n || n > MAX_STREAMS {
                    return Err("bad packets line".into());
                }
                self.packets = Some(
                    rest.iter()
                        .map(|s| num::<usize>(s))
                        .collect::<Result<_, _>>()?,
                );
            }
            ["RPT", "inexact", a, b] => self.inexact = Some((num(a)?, num(b)?)),
            ["RPT", "tb", n, rest @ ..] => {
                let n: usize = num(n)?;
                if rest.len() != n * 2 || n > MAX_STREAMS {
                    return Err("bad tb line".into());
                }
                self.tb = Some(
                    rest.chunks(2)
                        .map(|c| Ok((num::<i32>(c[0])?, num::<i32>(c[1])?)))
                        .collect::<Result<_, String>>()?,
                );
            }
            ["RPT", "meta", stream, rest @ ..] => {
                if self.meta.len() > MAX_STREAMS {
                    return Err("too many metadata reports".into());
                }
                let stream = if *stream == "-" {
                    None
                } else {
                    Some(num::<usize>(stream)?)
                };
                let (nt, rest) = rest.split_first().ok_or("bad meta line")?;
                let nt: usize = num(nt)?;
                if rest.len() < nt + 1 || nt > MAX_META_ENTRIES {
                    return Err("bad meta line".into());
                }
                let transferred = rest[..nt]
                    .iter()
                    .map(|h| unhex(h))
                    .collect::<Result<Vec<_>, _>>()?;
                let no: usize = num(rest[nt])?;
                if rest.len() != nt + 1 + no || no > MAX_META_ENTRIES {
                    return Err("bad meta line".into());
                }
                let omitted = rest[nt + 1..]
                    .iter()
                    .map(|h| unhex(h))
                    .collect::<Result<Vec<_>, _>>()?;
                self.meta.push(MetaReport {
                    stream,
                    transferred,
                    omitted,
                });
            }
            ["DONE"] => self.done = true,
            _ => {
                return Err(format!(
                    "unexpected line '{}'",
                    l.chars().take(40).collect::<String>()
                ));
            }
        }
        Ok(())
    }

    /// The report, when the helper finished (`DONE` seen).
    pub fn finish(self) -> Result<RemuxReport, String> {
        if let Some(e) = self.error {
            return Err(e);
        }
        if !self.done {
            return Err("the helper ended without finishing the copy".into());
        }
        let (inexact_timestamps, max_rounding_error_ns) = self.inexact.ok_or("no RPT inexact")?;
        Ok(RemuxReport {
            packets: self.packets.ok_or("no RPT packets")?,
            inexact_timestamps,
            max_rounding_error_ns,
            metadata: self.meta,
            out_time_bases: self.tb.ok_or("no RPT tb")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_scan() -> Scan {
        Scan {
            container: "mov,mp4,m4a,3gp,3g2,mj2".into(),
            container_metadata: vec![("title".into(), "a b\nc \u{105}".into())],
            streams: vec![
                StreamScan {
                    index: 0,
                    kind: StreamKind::Video,
                    id: 1,
                    time_base: (1, 90_000),
                    start_time: Some(0),
                    codec: "h264".into(),
                    metadata: vec![("language".into(), "und".into())],
                    packets: vec![
                        RawPacket {
                            pts: Some(0),
                            dts: Some(-3000),
                            duration: 3000,
                            key: true,
                            size: 10_000,
                        },
                        RawPacket {
                            pts: None,
                            dts: None,
                            duration: 0,
                            key: false,
                            size: 1,
                        },
                    ],
                    total_packets: 2,
                },
                StreamScan {
                    index: 1,
                    kind: StreamKind::Other(3),
                    id: 2,
                    time_base: (1, 1000),
                    start_time: None,
                    codec: String::new(),
                    metadata: vec![],
                    packets: vec![],
                    total_packets: 0,
                },
            ],
        }
    }

    #[test]
    fn a_scan_survives_the_round_trip_including_awkward_strings() {
        let s = sample_scan();
        let mut r = ScanReader::new(100);
        for l in scan_to_lines(&s) {
            r.line(&l).unwrap();
        }
        let b = r.finish().unwrap();
        assert_eq!(b.container, s.container);
        assert_eq!(b.container_metadata, s.container_metadata);
        assert_eq!(b.streams.len(), 2);
        assert_eq!(b.streams[0].packets, s.streams[0].packets);
        assert_eq!(b.streams[0].time_base, (1, 90_000));
        assert_eq!(b.streams[1].kind, StreamKind::Other(3));
    }

    #[test]
    fn a_truncated_scan_is_refused_not_used() {
        let lines = scan_to_lines(&sample_scan());
        let mut r = ScanReader::new(100);
        for l in &lines[..lines.len() - 1] {
            r.line(l).unwrap();
        }
        assert!(r.finish().is_err());
    }

    #[test]
    fn missing_or_extra_packet_lines_are_refused() {
        let lines = scan_to_lines(&sample_scan());
        // drop one packet line
        let mut r = ScanReader::new(100);
        let mut dropped = false;
        let mut failed = false;
        for l in &lines {
            if !dropped && l.starts_with("P ") {
                dropped = true;
                continue;
            }
            if r.line(l).is_err() {
                failed = true;
                break;
            }
        }
        assert!(failed);
        // one more than announced
        let mut r = ScanReader::new(100);
        let mut err = false;
        for l in &lines {
            if r.line(l).is_err() {
                err = true;
            }
            if l.starts_with("P ") && l.ends_with(" 10000") && r.line("P 1 1 1 0 1").is_err() {
                err = true;
            }
        }
        assert!(err);
    }

    #[test]
    fn the_packet_limit_and_garbage_are_refused() {
        let mut r = ScanReader::new(1);
        let mut err = false;
        for l in scan_to_lines(&sample_scan()) {
            if r.line(&l).is_err() {
                err = true;
                break;
            }
        }
        assert!(err, "2 packets with a limit of 1");
        let mut r = ScanReader::new(10);
        assert!(
            r.line("STREAM 0 v 1 1 1 - 00 0 0").is_err(),
            "STREAM before SCAN1"
        );
        assert!(r.line("hello world").is_err());
        assert!(unhex("zz").is_err());
        assert!(unhex("a").is_err());
        assert!(unhex("ff").is_err(), "not UTF-8");
    }

    #[test]
    fn a_job_survives_the_round_trip() {
        let j = RemuxJob {
            input: "C:\\a b\\x\u{105}.mp4".into(),
            output: "C:\\t\\o.tmp".into(),
            format: "mp4".into(),
            streams: vec![0, 2, 3],
            segments: vec![
                SegmentSpec {
                    shift: Time::new(-1, 3).unwrap(),
                    copies: vec![
                        StreamCopy {
                            src_stream: 0,
                            first: 5,
                            end: 90,
                            expect_first_pts: Some(1234),
                        },
                        StreamCopy {
                            src_stream: 2,
                            first: 0,
                            end: 0,
                            expect_first_pts: None,
                        },
                    ],
                },
                SegmentSpec {
                    shift: Time::from_secs(2),
                    copies: vec![],
                },
            ],
        };
        let b = job_from_text(&job_to_text(&j)).unwrap();
        assert_eq!(b.input, j.input);
        assert_eq!(b.output, j.output);
        assert_eq!(b.streams, j.streams);
        assert_eq!(b.segments.len(), 2);
        assert_eq!(b.segments[0].shift, Time::new(-1, 3).unwrap());
        assert_eq!(b.segments[0].copies.len(), 2);
        assert_eq!(b.segments[0].copies[1].expect_first_pts, None);
        assert!(
            job_from_text("JOB1\nSEG 0 1 2\nCOPY 0 0 1 -\n").is_err(),
            "fewer copies than announced"
        );
        assert!(job_from_text("nonsense").is_err());
    }

    #[test]
    fn a_report_survives_the_round_trip_and_an_error_wins() {
        let r = RemuxReport {
            packets: vec![10, 20],
            inexact_timestamps: 3,
            max_rounding_error_ns: -7,
            metadata: vec![
                MetaReport {
                    stream: None,
                    transferred: vec!["title".into()],
                    omitted: vec!["x".into(), "y".into()],
                },
                MetaReport {
                    stream: Some(1),
                    transferred: vec![],
                    omitted: vec![],
                },
            ],
            out_time_bases: vec![(1, 15360), (1, 48000)],
        };
        let mut rd = ReportReader::default();
        for l in report_to_lines(&r) {
            rd.line(&l).unwrap();
        }
        let b = rd.finish().unwrap();
        assert_eq!(b.packets, r.packets);
        assert_eq!(b.max_rounding_error_ns, -7);
        assert_eq!(b.out_time_bases, r.out_time_bases);
        assert_eq!(b.metadata, r.metadata);
        let mut rd = ReportReader::default();
        rd.line(&format!("ERR {}", hex("boom"))).unwrap();
        assert_eq!(rd.finish().unwrap_err(), "boom");
        assert!(ReportReader::default().finish().is_err(), "no DONE");
    }
}
