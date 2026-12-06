//! Verification of a written file against the plan: the file is re-opened from disk by the demuxer (not trusted from the writer's own counters) and
//! every packet is compared with what the plan said it would contain. Only a file that passes is published.

use edit_core::time::{Rounding, Time, TimeBase};
use player_ffmpeg::Ffmpeg;
use player_ffmpeg::mux::{RemuxJob, RemuxReport, StreamKind};

use crate::facts::{MAX_SCAN_PACKETS, Prepared};

/// What the verification saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    /// Packets per output stream.
    pub packets: Vec<usize>,
    /// Presentation time of the first video frame of the file.
    pub first_video_pts: Time,
    /// End of the last video frame of the file.
    pub video_end: Time,
    /// `video_end - first_video_pts` (what a player will show as the length).
    pub video_duration: Time,
    /// Size of the file in bytes.
    pub bytes: u64,
}

fn tb(t: (i32, i32)) -> Result<TimeBase, String> {
    TimeBase::new(
        u32::try_from(t.0).map_err(|_| "negative time base")?,
        u32::try_from(t.1).map_err(|_| "negative time base")?,
    )
    .map_err(|e| e.to_string())
}

/// Checks `path` against `job`. `cancel` is polled while the file is read.
pub fn verify_output(
    ff: &Ffmpeg,
    path: &str,
    job: &RemuxJob,
    prep: &Prepared,
    rep: &RemuxReport,
    cancel: &dyn Fn() -> bool,
) -> Result<VerifyReport, String> {
    let bytes = std::fs::metadata(path)
        .map_err(|e| format!("cannot read the written file: {e}"))?
        .len();
    if bytes == 0 {
        return Err("the written file is empty".into());
    }
    let out = ff
        .scan(path, cancel, MAX_SCAN_PACKETS)
        .map_err(|e| format!("the written file cannot be read back: {e}"))?;
    let wanted: Vec<_> = out
        .streams
        .iter()
        .filter(|s| !matches!(s.kind, StreamKind::Other(_)))
        .collect();
    if wanted.len() != job.streams.len() || out.streams.len() != job.streams.len() {
        return Err(format!(
            "expected {} streams, the file has {}",
            job.streams.len(),
            out.streams.len()
        ));
    }
    let mut counts = Vec::new();
    let mut first_video = None;
    let mut video_end = None;
    for (k, &src_idx) in job.streams.iter().enumerate() {
        let src = prep
            .stream(src_idx)
            .ok_or("internal: unknown source stream")?;
        let o = &out.streams[k];
        if o.kind != src.kind {
            return Err(format!(
                "output stream {k} has another kind than its source"
            ));
        }
        let itb = tb(src.time_base)?;
        let otb = tb(o.time_base)?;
        if (o.time_base.0, o.time_base.1) != rep.out_time_bases[k] {
            return Err(format!(
                "output stream {k}: time base {:?} differs from the one the writer used {:?}",
                o.time_base, rep.out_time_bases[k]
            ));
        }
        // expected packets, in write order
        let mut expect: Vec<(i64, bool)> = Vec::new();
        for seg in &job.segments {
            let c = &seg.copies[k];
            for p in &src.packets[c.first..c.end] {
                let pts = p.pts.ok_or("a copied packet has no timestamp")?;
                let t = Time::from_ticks(pts, itb)
                    .checked_add(seg.shift)
                    .ok_or("time overflow")?;
                expect.push((
                    t.to_ticks(otb, Rounding::Nearest)
                        .map_err(|e| e.to_string())?,
                    p.key,
                ));
            }
        }
        if o.packets.len() != expect.len() {
            return Err(format!(
                "stream {k}: {} packets written, {} planned",
                o.packets.len(),
                expect.len()
            ));
        }
        for (i, (got, (want_pts, want_key))) in o.packets.iter().zip(&expect).enumerate() {
            if got.pts != Some(*want_pts) {
                return Err(format!(
                    "stream {k}, packet {i}: presentation time {:?} instead of {want_pts}",
                    got.pts
                ));
            }
            if got.key != *want_key && o.kind == StreamKind::Video {
                return Err(format!(
                    "stream {k}, packet {i}: key-frame flag differs from the source"
                ));
            }
        }
        if let Some(i) = o
            .packets
            .windows(2)
            .position(|w| match (w[0].dts, w[1].dts) {
                (Some(a), Some(b)) => b <= a,
                _ => false,
            })
        {
            return Err(format!(
                "stream {k}: decoding timestamps do not increase at packet {}",
                i + 1
            ));
        }
        if o.kind == StreamKind::Video {
            if let Some(p) = o.packets.first()
                && !p.key
            {
                return Err("the file does not start with a key frame".into());
            }
            let min = o.packets.iter().filter_map(|p| p.pts).min();
            let end = o
                .packets
                .iter()
                .filter_map(|p| p.pts.map(|t| t + p.duration))
                .max();
            first_video = min.map(|m| Time::from_ticks(m, otb));
            video_end = end.map(|m| Time::from_ticks(m, otb));
        }
        counts.push(o.packets.len());
    }
    let (Some(first), Some(end)) = (first_video, video_end) else {
        return Err("the file has no video packets".into());
    };
    let dur = end.checked_sub(first).ok_or("time overflow")?;
    Ok(VerifyReport {
        packets: counts,
        first_video_pts: first,
        video_end: end,
        video_duration: dur,
        bytes,
    })
}
