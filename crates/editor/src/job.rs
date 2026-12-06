//! From a fast-save plan to FFmpeg stream-copy jobs.

use edit_core::plan::{FastSavePlan, FilePlan};
use player_ffmpeg::mux::{RemuxJob, SegmentSpec, StreamCopy};

use crate::facts::Prepared;

/// Container overhead allowance of the size estimate (muxer tables, interleaving).
const OVERHEAD_PERCENT: u64 = 2;

/// The job of output file `file` of `plan`. `output` is the (temporary) destination path.
pub fn remux_job(
    plan: &FastSavePlan,
    file: &FilePlan,
    prep: &Prepared,
    input: &str,
    output: &str,
) -> Result<RemuxJob, String> {
    let mut streams = vec![prep.video_stream];
    for t in &plan.tracks {
        streams.push(
            prep.stream_of(t)
                .ok_or_else(|| format!("track {t} is not in the source"))?,
        );
    }
    let vscan = prep.video_scan();
    let mut segments = Vec::new();
    for seg in &file.segments {
        let shift = seg
            .out_start
            .checked_sub(seg.cut.video.first_pts)
            .ok_or("time overflow")?;
        let mut copies = vec![StreamCopy {
            src_stream: prep.video_stream,
            first: seg.cut.video.first_packet,
            end: seg.cut.video.end_packet,
            expect_first_pts: vscan
                .packets
                .get(seg.cut.video.first_packet)
                .and_then(|p| p.pts),
        }];
        for (ti, t) in plan.tracks.iter().enumerate() {
            let a = seg
                .audio
                .get(ti)
                .ok_or("internal: a segment lacks an audio cut")?;
            if a.id != *t {
                return Err("internal: audio cuts out of order".into());
            }
            let si = prep.stream_of(t).ok_or("internal: unknown track")?;
            let s = prep.stream(si).ok_or("internal: unknown stream")?;
            copies.push(StreamCopy {
                src_stream: si,
                first: a.first_packet,
                end: a.end_packet,
                expect_first_pts: if a.is_empty() {
                    None
                } else {
                    s.packets.get(a.first_packet).and_then(|p| p.pts)
                },
            });
        }
        segments.push(SegmentSpec { shift, copies });
    }
    Ok(RemuxJob {
        input: input.to_string(),
        output: output.to_string(),
        format: prep.out_format.to_string(),
        streams,
        segments,
    })
}

/// Estimated size in bytes of the output file (packet payloads of the planned ranges plus a small allowance).
#[must_use]
pub fn estimate_bytes(job: &RemuxJob, prep: &Prepared) -> u64 {
    let mut total = 0u64;
    for seg in &job.segments {
        for c in &seg.copies {
            if let Some(s) = prep.stream(c.src_stream) {
                total += s.packets[c.first.min(s.packets.len())..c.end.min(s.packets.len())]
                    .iter()
                    .map(|p| u64::try_from(p.size).unwrap_or(0))
                    .sum::<u64>();
            }
        }
    }
    total + total * OVERHEAD_PERCENT / 100
}
