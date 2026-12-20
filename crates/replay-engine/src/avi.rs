//! A streaming AVI writer: the ONLY way pictures and several audio tracks reach the single FFmpeg process of a session (ADR 0077).
//!
//! One uncompressed BGRA video stream (top-down: negative `biHeight`) and N independent PCM streams (48 kHz, 2 channels, signed 16 bit little-endian).
//! The container carries no timestamps: FFmpeg derives them from the frame count (constant frame rate) and from the byte count of every audio stream, so
//! the caller is responsible for writing exactly one picture per slot and exactly the samples of the slot to every track (silence for a gap). Sizes in the
//! header are the "unknown" value `0xFFFFFFFF`: the stream is read live from a pipe and never seeked.

use std::io::{self, Write};

pub const AUDIO_RATE: u32 = 48_000;
pub const AUDIO_CHANNELS: u16 = 2;
/// Bytes of one PCM frame (all channels).
pub const AUDIO_FRAME_BYTES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AviSpec {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub audio_tracks: u32,
}

impl AviSpec {
    #[must_use]
    pub fn frame_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

fn chunk(tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(8 + data.len() + 1);
    v.extend_from_slice(tag);
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(data);
    if data.len() % 2 == 1 {
        v.push(0);
    }
    v
}

fn list(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(12 + body.len());
    v.extend_from_slice(b"LIST");
    v.extend_from_slice(&(4 + body.len() as u32).to_le_bytes());
    v.extend_from_slice(kind);
    v.extend_from_slice(body);
    v
}

fn u32s(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// The header of the stream, up to and including the start of the `movi` list.
#[must_use]
pub fn header(spec: &AviSpec) -> Vec<u8> {
    let frame = spec.frame_bytes() as u32;
    let avih = u32s(&[
        1_000_000 / spec.fps.max(1),
        0,
        0,
        0x10, // AVIF_HASINDEX is NOT set: there is no index (a live stream)
        0xFFFF_FFFF,
        0,
        1 + spec.audio_tracks,
        frame,
        spec.width,
        spec.height,
        0,
        0,
        0,
        0,
    ]);
    let mut strh = Vec::new();
    strh.extend_from_slice(b"vids");
    strh.extend_from_slice(b"DIB ");
    strh.extend(u32s(&[
        0,
        0,
        0,
        1,
        spec.fps,
        0,
        0xFFFF_FFFF,
        frame,
        0xFFFF_FFFF,
        0,
    ]));
    strh.extend_from_slice(&[0u8; 8]);
    let mut strf = Vec::new();
    strf.extend(u32s(&[40, spec.width]));
    strf.extend_from_slice(&(-(spec.height as i32)).to_le_bytes());
    strf.extend_from_slice(&1u16.to_le_bytes());
    strf.extend_from_slice(&32u16.to_le_bytes());
    strf.extend(u32s(&[0, frame, 0, 0, 0, 0]));
    let mut body = chunk(b"avih", &avih);
    let mut video = chunk(b"strh", &strh);
    video.extend(chunk(b"strf", &strf));
    body.extend(list(b"strl", &video));
    let block = AUDIO_CHANNELS as u32 * 2;
    for _ in 0..spec.audio_tracks {
        let mut ah = Vec::new();
        ah.extend_from_slice(b"auds");
        ah.extend_from_slice(&[0u8; 4]);
        ah.extend(u32s(&[
            0,
            0,
            0,
            block,
            AUDIO_RATE * block,
            0,
            0xFFFF_FFFF,
            AUDIO_RATE * block,
            0xFFFF_FFFF,
            block,
        ]));
        ah.extend_from_slice(&[0u8; 8]);
        let mut af = Vec::new();
        af.extend_from_slice(&1u16.to_le_bytes());
        af.extend_from_slice(&AUDIO_CHANNELS.to_le_bytes());
        af.extend_from_slice(&AUDIO_RATE.to_le_bytes());
        af.extend_from_slice(&(AUDIO_RATE * block).to_le_bytes());
        af.extend_from_slice(&(block as u16).to_le_bytes());
        af.extend_from_slice(&16u16.to_le_bytes());
        af.extend_from_slice(&0u16.to_le_bytes());
        let mut audio = chunk(b"strh", &ah);
        audio.extend(chunk(b"strf", &af));
        body.extend(list(b"strl", &audio));
    }
    let hdrl = list(b"hdrl", &body);
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    out.extend_from_slice(b"AVI ");
    out.extend(hdrl);
    out.extend_from_slice(b"LIST");
    out.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    out.extend_from_slice(b"movi");
    out
}

/// Writes the stream to any `Write` (the stdin of the FFmpeg process, or a `Vec` in a test).
#[derive(Debug)]
pub struct AviWriter<W: Write> {
    out: W,
    spec: AviSpec,
    pub frames: u64,
    pub audio_bytes: Vec<u64>,
}

impl<W: Write> AviWriter<W> {
    pub fn new(mut out: W, spec: AviSpec) -> io::Result<Self> {
        out.write_all(&header(&spec))?;
        Ok(Self {
            out,
            spec,
            frames: 0,
            audio_bytes: vec![0; spec.audio_tracks as usize],
        })
    }

    pub fn write_video(&mut self, frame: &[u8]) -> io::Result<()> {
        if frame.len() != self.spec.frame_bytes() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame size"));
        }
        self.out.write_all(b"00db")?;
        self.out.write_all(&(frame.len() as u32).to_le_bytes())?;
        self.out.write_all(frame)?;
        self.frames += 1;
        Ok(())
    }

    pub fn write_audio(&mut self, track: usize, pcm: &[u8]) -> io::Result<()> {
        if track >= self.audio_bytes.len() || !pcm.len().is_multiple_of(AUDIO_FRAME_BYTES) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "audio chunk"));
        }
        if pcm.is_empty() {
            return Ok(());
        }
        let tag = [b'0', b'1' + track as u8, b'w', b'b'];
        self.out.write_all(&tag)?;
        self.out.write_all(&(pcm.len() as u32).to_le_bytes())?;
        self.out.write_all(pcm)?;
        self.audio_bytes[track] += pcm.len() as u64;
        Ok(())
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }

    pub fn into_inner(self) -> W {
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_declares_one_video_and_n_audio_streams_with_unknown_sizes() {
        let spec = AviSpec {
            width: 64,
            height: 32,
            fps: 60,
            audio_tracks: 3,
        };
        let h = header(&spec);
        assert_eq!(&h[0..4], b"RIFF");
        assert_eq!(&h[4..8], &0xFFFF_FFFFu32.to_le_bytes());
        assert_eq!(&h[8..12], b"AVI ");
        assert_eq!(&h[h.len() - 4..], b"movi");
        let count = |needle: &[u8]| h.windows(4).filter(|w| *w == needle).count();
        assert_eq!(count(b"vids"), 1);
        assert_eq!(count(b"auds"), 3);
        assert_eq!(count(b"strl"), 4);
        // the video height is negative: top-down pictures
        let pos = h.windows(4).position(|w| w == b"strf").expect("strf");
        let bi = &h[pos + 8..pos + 8 + 40];
        assert_eq!(u32::from_le_bytes([bi[0], bi[1], bi[2], bi[3]]), 40);
        assert_eq!(i32::from_le_bytes([bi[8], bi[9], bi[10], bi[11]]), -32);
        assert_eq!(u16::from_le_bytes([bi[14], bi[15]]), 32);
    }

    #[test]
    fn chunks_are_tagged_per_stream_and_sizes_are_checked() {
        let spec = AviSpec {
            width: 4,
            height: 2,
            fps: 60,
            audio_tracks: 2,
        };
        let mut w = AviWriter::new(Vec::new(), spec).expect("writer");
        let start = header(&spec).len();
        w.write_video(&[7u8; 32]).expect("video");
        w.write_audio(0, &[1u8; 8]).expect("a0");
        w.write_audio(1, &[2u8; 4]).expect("a1");
        assert!(
            w.write_video(&[0u8; 31]).is_err(),
            "a short picture is refused"
        );
        assert!(
            w.write_audio(2, &[0u8; 4]).is_err(),
            "an unknown track is refused"
        );
        assert!(
            w.write_audio(0, &[0u8; 3]).is_err(),
            "a partial PCM frame is refused"
        );
        assert_eq!((w.frames, w.audio_bytes.clone()), (1, vec![8, 4]));
        let bytes = w.into_inner();
        let body = &bytes[start..];
        assert_eq!(&body[0..4], b"00db");
        assert_eq!(u32::from_le_bytes([body[4], body[5], body[6], body[7]]), 32);
        assert_eq!(&body[40..44], b"01wb");
        assert_eq!(&body[40 + 16..40 + 20], b"02wb");
    }
}
