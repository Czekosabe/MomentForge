//! From a packet scan to the facts the edit core plans on.

use edit_core::index::{AudioIndex, AudioPacket, IndexError, PacketEntry, VideoIndex};
use edit_core::plan::SourceFacts;
use edit_core::time::TimeBase;
use player_ffmpeg::mux::{Scan, StreamKind, StreamScan};

/// Upper bound of packets the editor indexes (the scan refuses more).
pub const MAX_SCAN_PACKETS: usize = 2_500_000;

/// A scanned recording ready for planning.
#[derive(Debug, Clone)]
pub struct Prepared {
    /// Planning facts.
    pub facts: SourceFacts,
    /// The scan the facts came from (sizes and expected timestamps are read from it).
    pub scan: Scan,
    /// Container stream index of the video stream.
    pub video_stream: i32,
    /// Audio track ids (`track:<container id>`) with their container stream indexes, container order. Includes tracks that could not be indexed.
    pub audio_streams: Vec<(String, i32)>,
    /// Output container for a stream copy: `mp4`, `matroska` or `webm`.
    pub out_format: &'static str,
    /// Things the user may want to know about how the facts were obtained (estimated durations).
    pub notes: Vec<String>,
    /// The same remarks in English.
    pub notes_en: Vec<String>,
}

/// Why a scan cannot be edited at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareError {
    /// No video stream.
    NoVideo,
    /// The container is not one of MP4/MOV, Matroska, WebM.
    UnsupportedContainer(String),
    /// The video stream cannot be indexed (missing or duplicate presentation timestamps, no packets, too many).
    VideoIndex(String),
}

impl std::fmt::Display for PrepareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PrepareError::NoVideo => f.write_str("the file has no video stream"),
            PrepareError::UnsupportedContainer(c) => write!(
                f,
                "container '{c}' is not supported for editing (MP4/MOV, Matroska, WebM)"
            ),
            PrepareError::VideoIndex(e) => write!(
                f,
                "the video timestamps cannot be used for exact editing: {e}"
            ),
        }
    }
}

impl std::error::Error for PrepareError {}

fn time_base(s: &StreamScan) -> Option<TimeBase> {
    TimeBase::new(
        u32::try_from(s.time_base.0).ok()?,
        u32::try_from(s.time_base.1).ok()?,
    )
    .ok()
}

/// Stable track id: the container's own track id, never a role or a position.
#[must_use]
pub fn track_id(s: &StreamScan, all: &[StreamScan]) -> String {
    let dup = all
        .iter()
        .filter(|o| o.kind == StreamKind::Audio && o.id == s.id)
        .count()
        > 1;
    if dup {
        format!("track:{}@{}", s.id, s.index)
    } else {
        format!("track:{}", s.id)
    }
}

fn most_common_duration(s: &StreamScan) -> Option<i64> {
    let mut counts: Vec<(i64, usize)> = Vec::new();
    for p in s.packets.iter().filter(|p| p.duration > 0) {
        match counts.iter_mut().find(|(d, _)| *d == p.duration) {
            Some(c) => c.1 += 1,
            None => counts.push((p.duration, 1)),
        }
    }
    counts.into_iter().max_by_key(|(_, n)| *n).map(|(d, _)| d)
}

fn index_error(e: &IndexError) -> String {
    e.to_string()
}

/// Builds the planning facts of a scan. Audio tracks that cannot be indexed are kept as *unindexed with a reason*: their placement is unknown and
/// any save that keeps them is refused (it is never assumed to be zero).
pub fn prepare(scan: Scan, input_extension: &str) -> Result<Prepared, PrepareError> {
    let out_format = if scan.container.split(',').any(|n| n == "mov" || n == "mp4") {
        "mp4"
    } else if scan.container.split(',').any(|n| n == "matroska") {
        if input_extension.eq_ignore_ascii_case("webm") {
            "webm"
        } else {
            "matroska"
        }
    } else {
        return Err(PrepareError::UnsupportedContainer(scan.container.clone()));
    };
    let v = scan
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Video)
        .ok_or(PrepareError::NoVideo)?;
    let vtb = time_base(v).ok_or_else(|| PrepareError::VideoIndex("invalid time base".into()))?;
    let packets: Vec<PacketEntry> = v
        .packets
        .iter()
        .map(|p| PacketEntry {
            pts: p.pts,
            dts: p.dts,
            duration: p.duration,
            key: p.key,
        })
        .collect();
    let video =
        VideoIndex::new(vtb, packets).map_err(|e| PrepareError::VideoIndex(index_error(&e)))?;
    let mut audio = Vec::new();
    let mut unindexed = Vec::new();
    let mut audio_streams = Vec::new();
    let mut notes = Vec::new();
    let mut notes_en = Vec::new();
    for s in scan.streams.iter().filter(|s| s.kind == StreamKind::Audio) {
        let id = track_id(s, &scan.streams);
        audio_streams.push((id.clone(), s.index));
        let Some(tb) = time_base(s) else {
            unindexed.push((id, "invalid time base"));
            continue;
        };
        if s.packets.iter().any(|p| p.pts.is_none()) {
            unindexed.push((id, "a packet of the track has no timestamp"));
            continue;
        }
        let missing = s.packets.iter().filter(|p| p.duration <= 0).count();
        let mut fill = 0i64;
        if missing > 0 {
            // A few packets without a stated duration (Matroska often omits it for the first or last block) get the most common duration of the track.
            // Many missing durations mean the track's continuity cannot be judged: it is not indexed.
            let mode = most_common_duration(s);
            match mode {
                Some(m) if missing <= (s.packets.len() / 100).max(2) => {
                    fill = m;
                    notes.push(format!("{id}: czas trwania {missing} pakietów oszacowano na {m} tyknięć (najczęstszy w tej ścieżce)"));
                    notes_en.push(format!("{id}: the duration of {missing} packets was estimated as {m} ticks (the most common one on this track)"));
                }
                _ => {
                    unindexed.push((id, "packet durations are not stated"));
                    continue;
                }
            }
        }
        let pk: Vec<AudioPacket> = s
            .packets
            .iter()
            .map(|p| AudioPacket {
                pts: p.pts.unwrap_or(0),
                duration: if p.duration > 0 { p.duration } else { fill },
            })
            .collect();
        match AudioIndex::new(id.clone(), tb, pk, None, None) {
            Ok(a) => audio.push(a),
            Err(IndexError::NonMonotonic { .. }) => {
                unindexed.push((id, "the track's timestamps are not strictly increasing"))
            }
            Err(_) => unindexed.push((id, "the track cannot be indexed")),
        }
    }
    Ok(Prepared {
        facts: SourceFacts {
            video,
            audio,
            unindexed,
        },
        video_stream: v.index,
        audio_streams,
        out_format,
        notes,
        notes_en,
        scan,
    })
}

impl Prepared {
    /// The video stream of the scan.
    #[must_use]
    pub fn video_scan(&self) -> &StreamScan {
        self.scan
            .streams
            .iter()
            .find(|s| s.index == self.video_stream)
            .unwrap_or(&self.scan.streams[0])
    }

    /// Container stream index of an audio track id.
    #[must_use]
    pub fn stream_of(&self, track: &str) -> Option<i32> {
        self.audio_streams
            .iter()
            .find(|(id, _)| id == track)
            .map(|(_, i)| *i)
    }

    /// Ids of all audio tracks, container order.
    #[must_use]
    pub fn track_ids(&self) -> Vec<String> {
        self.audio_streams
            .iter()
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The scan of a stream by container index.
    #[must_use]
    pub fn stream(&self, index: i32) -> Option<&StreamScan> {
        self.scan.streams.iter().find(|s| s.index == index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use player_ffmpeg::mux::RawPacket;

    fn pk(pts: i64, dur: i64, key: bool) -> RawPacket {
        RawPacket {
            pts: Some(pts),
            dts: Some(pts),
            duration: dur,
            key,
            size: 100,
        }
    }

    fn stream(
        index: i32,
        kind: StreamKind,
        id: i64,
        tb: (i32, i32),
        packets: Vec<RawPacket>,
    ) -> StreamScan {
        StreamScan {
            index,
            kind,
            id,
            time_base: tb,
            start_time: None,
            codec: "x".into(),
            metadata: vec![],
            packets,
            total_packets: 0,
        }
    }

    fn scan(streams: Vec<StreamScan>, container: &str) -> Scan {
        Scan {
            streams,
            container_metadata: vec![],
            container: container.into(),
        }
    }

    fn video() -> StreamScan {
        stream(
            0,
            StreamKind::Video,
            1,
            (1, 15360),
            (0..30).map(|i| pk(i * 512, 512, i % 10 == 0)).collect(),
        )
    }

    #[test]
    fn audio_that_cannot_be_placed_is_unindexed_with_a_reason_never_zero() {
        let good = stream(
            1,
            StreamKind::Audio,
            2,
            (1, 48000),
            (0..10).map(|i| pk(i * 1024, 1024, true)).collect(),
        );
        let nodur = stream(
            2,
            StreamKind::Audio,
            3,
            (1, 48000),
            (0..10).map(|i| pk(i * 1024, 0, true)).collect(),
        );
        let nots = stream(
            3,
            StreamKind::Audio,
            4,
            (1, 48000),
            vec![RawPacket {
                pts: None,
                ..pk(0, 1024, true)
            }],
        );
        let dup = stream(
            4,
            StreamKind::Audio,
            5,
            (1, 48000),
            vec![pk(0, 1024, true), pk(0, 1024, true)],
        );
        let p = prepare(
            scan(
                vec![video(), good, nodur, nots, dup],
                "mov,mp4,m4a,3gp,3g2,mj2",
            ),
            "mp4",
        )
        .unwrap();
        assert_eq!(p.facts.audio.len(), 1);
        assert_eq!(p.facts.audio[0].id(), "track:2");
        let reasons: Vec<_> = p
            .facts
            .unindexed
            .iter()
            .map(|(i, r)| (i.as_str(), *r))
            .collect();
        assert_eq!(reasons.len(), 3);
        assert!(
            reasons
                .iter()
                .any(|(i, r)| *i == "track:3" && r.contains("durations"))
        );
        assert!(
            reasons
                .iter()
                .any(|(i, r)| *i == "track:4" && r.contains("no timestamp"))
        );
        assert!(
            reasons
                .iter()
                .any(|(i, r)| *i == "track:5" && r.contains("increasing"))
        );
        assert_eq!(
            p.track_ids(),
            vec!["track:2", "track:3", "track:4", "track:5"]
        );
        assert_eq!(p.stream_of("track:4"), Some(3));
        assert_eq!(p.out_format, "mp4");
    }

    #[test]
    fn a_few_missing_durations_are_estimated_and_noted_many_are_refused() {
        let mut pk: Vec<RawPacket> = (0..400).map(|i| pk(i * 1024 + 72000, 1024, true)).collect();
        pk[0].duration = 0; // the first block of a delayed Matroska track
        let one = stream(1, StreamKind::Audio, 2, (1, 48000), pk.clone());
        let p = prepare(scan(vec![video(), one], "matroska,webm"), "mkv").unwrap();
        assert_eq!(p.facts.audio.len(), 1, "{:?}", p.facts.unindexed);
        assert!(
            p.notes
                .iter()
                .any(|n| n.contains("oszacowano") && n.contains("1024")),
            "{:?}",
            p.notes
        );
        for p in pk.iter_mut().take(100) {
            p.duration = 0;
        }
        let many = stream(1, StreamKind::Audio, 2, (1, 48000), pk);
        let p = prepare(scan(vec![video(), many], "matroska,webm"), "mkv").unwrap();
        assert!(p.facts.audio.is_empty() && p.facts.unindexed.len() == 1);
    }

    #[test]
    fn containers_and_missing_video_are_decided_up_front() {
        let a = stream(1, StreamKind::Audio, 2, (1, 48000), vec![pk(0, 1024, true)]);
        assert_eq!(
            prepare(scan(vec![a.clone()], "matroska,webm"), "mkv").unwrap_err(),
            PrepareError::NoVideo
        );
        assert_eq!(
            prepare(scan(vec![video(), a.clone()], "matroska,webm"), "mkv")
                .unwrap()
                .out_format,
            "matroska"
        );
        assert_eq!(
            prepare(scan(vec![video(), a.clone()], "matroska,webm"), "WEBM")
                .unwrap()
                .out_format,
            "webm"
        );
        assert!(matches!(
            prepare(scan(vec![video()], "avi"), "avi").unwrap_err(),
            PrepareError::UnsupportedContainer(_)
        ));
        let dup_pts = stream(
            0,
            StreamKind::Video,
            1,
            (1, 15360),
            vec![pk(0, 512, true), pk(0, 512, false)],
        );
        assert!(matches!(
            prepare(scan(vec![dup_pts], "mov,mp4"), "mp4").unwrap_err(),
            PrepareError::VideoIndex(_)
        ));
    }

    #[test]
    fn two_streams_with_one_container_id_get_distinct_track_ids() {
        let a = stream(1, StreamKind::Audio, 2, (1, 48000), vec![pk(0, 1024, true)]);
        let b = stream(2, StreamKind::Audio, 2, (1, 48000), vec![pk(0, 1024, true)]);
        let p = prepare(scan(vec![video(), a, b], "matroska,webm"), "mkv").unwrap();
        assert_eq!(p.track_ids(), vec!["track:2@1", "track:2@2"]);
    }
}
