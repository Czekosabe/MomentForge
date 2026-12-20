//! Independent verification of finished clips by DECODING them (not by trusting the muxer's bookkeeping): the frame number and the marker of every decoded
//! picture are read back from the cell bands that `synth` draws.

use crate::synth::{BAND, CELL, FRAME_BITS, MARKER_BITS};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRead {
    /// The frame number, `None` when the picture is not a numbered picture (the inverted band does not match).
    pub index: Option<u32>,
    pub marker: Option<u32>,
}

fn read_band(luma: &[u8], stride: usize, row0: usize, bits: usize) -> Option<u32> {
    let mut v = 0u32;
    for i in 0..bits {
        let x = i * CELL + CELL / 2;
        let top = luma[(row0 + BAND / 2) * stride + x] >= 128;
        let bottom = luma[(row0 + BAND + BAND / 2) * stride + x] >= 128;
        if top == bottom {
            return None;
        }
        v = (v << 1) | u32::from(top);
    }
    Some(v)
}

/// Decodes every picture of the first video stream and reads its frame number and marker. Every decoded picture is returned (no frame is dropped or
/// repeated by the reader: `-fps_mode passthrough`).
pub fn read_frames(
    ffmpeg: &Path,
    clip: &Path,
    call_log: Option<&Path>,
) -> Result<Vec<FrameRead>, String> {
    if let Some(p) = call_log
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
    {
        let _ =
            std::io::Write::write_all(&mut f, b"{\"engine_call\":0,\"tag\":\"verify-decode\"}\n");
    }
    let w = FRAME_BITS.max(MARKER_BITS) * CELL;
    let h = 4 * BAND;
    let mut child = Command::new(ffmpeg)
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(clip)
        .args(["-map", "0:v:0", "-fps_mode", "passthrough", "-vf"])
        .arg(format!("crop={w}:{h}:0:0,format=gray"))
        .args(["-f", "rawvideo", "-pix_fmt", "gray", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| format!("decoder: {e}"))?;
    let mut out = child.stdout.take().ok_or("no decoder output")?;
    let mut frames = Vec::new();
    let mut buf = vec![0u8; w * h];
    loop {
        let mut got = 0;
        while got < buf.len() {
            match out.read(&mut buf[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) => return Err(format!("decoder read: {e}")),
            }
        }
        if got < buf.len() {
            break;
        }
        frames.push(FrameRead {
            index: read_band(&buf, w, 0, FRAME_BITS),
            marker: read_band(&buf, w, 2 * BAND, MARKER_BITS),
        });
    }
    let status = child.wait().map_err(|e| format!("decoder wait: {e}"))?;
    if status.success() {
        Ok(frames)
    } else {
        Err("the decoder reported an error".into())
    }
}

/// Summary of a decoded sequence against an expected contiguous range of frame numbers `[first, last]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequenceCheck {
    pub frames: usize,
    pub first: Option<u32>,
    pub last: Option<u32>,
    pub unreadable: usize,
    pub gaps: usize,
    pub repeats: usize,
    pub out_of_order: usize,
}

#[must_use]
pub fn check_sequence(frames: &[FrameRead]) -> SequenceCheck {
    let mut c = SequenceCheck {
        frames: frames.len(),
        first: None,
        last: None,
        unreadable: 0,
        gaps: 0,
        repeats: 0,
        out_of_order: 0,
    };
    let mut prev: Option<u32> = None;
    for f in frames {
        let Some(i) = f.index else {
            c.unreadable += 1;
            continue;
        };
        c.first.get_or_insert(i);
        c.last = Some(i);
        if let Some(p) = prev {
            match i.cmp(&(p + 1)) {
                std::cmp::Ordering::Equal => {}
                std::cmp::Ordering::Greater => c.gaps += 1,
                std::cmp::Ordering::Less if i == p => c.repeats += 1,
                std::cmp::Ordering::Less => c.out_of_order += 1,
            }
        }
        prev = Some(i);
    }
    c
}
