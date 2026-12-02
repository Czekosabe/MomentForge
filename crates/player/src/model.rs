//! Time units and the track model. Media time is in 100 ns units (as in Media Foundation and the PoC); audio frames are at the mixer rate.

/// Media time units per second (100 ns).
pub const HNS_PER_S: i64 = 10_000_000;
/// Mixer / output sample rate. The device format is requested at this rate; the system converts when the endpoint differs.
pub const RATE: u32 = 48_000;
/// Channels of the mixer output (interleaved).
pub const CH: usize = 2;
/// Frames per mixer block (10 ms).
pub const BLOCK_FRAMES: usize = 480;

/// Frame index (at `RATE`) of a media time; negative times clamp to 0.
#[must_use]
pub fn frame_of(hns: i64) -> u64 {
    (hns.max(0) as u128 * u128::from(RATE) / HNS_PER_S as u128) as u64
}

/// Media time of a frame index.
#[must_use]
pub fn hns_of(frame: u64) -> i64 {
    (u128::from(frame) * HNS_PER_S as u128 / u128::from(RATE)) as i64
}

/// How the link between a container track and the backend stream was established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Binding {
    /// Verified from the file itself: the text says how (e.g. the stream properties allow exactly one assignment).
    Verified(String),
    /// Assigned by an order rule that was MEASURED on test files but cannot be verified from this file's metadata (identical stream parameters).
    /// The name is shown, marked as "by rule".
    Rule(String),
    /// Not verified: the track must not be presented as identified (neutral label, no container name).
    Unverified(String),
}

impl Binding {
    /// True when the container name may be shown at all.
    #[must_use]
    pub fn name_allowed(&self) -> bool {
        !matches!(self, Binding::Unverified(_))
    }
}

/// One audio track of a clip as the UI shows it. No role is derived from the position of the track.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackInfo {
    /// Position among the audio tracks in file order (informational, never an identity).
    pub ordinal: usize,
    /// Container track id (0 when the file states none).
    pub container_track_id: u64,
    /// Name written by the recorder, if any.
    pub name: Option<String>,
    /// Normalised codec name.
    pub codec: String,
    /// Channels as stated by the container (the mixer always outputs stereo).
    pub channels: u32,
    /// Sample rate as stated by the container.
    pub sample_rate: u32,
    /// Language as written in the file.
    pub language: Option<String>,
    /// Binding to the backend stream.
    pub binding: Binding,
}

impl TrackInfo {
    /// The label shown to the user: the real name when the container has one, otherwise a neutral "Ścieżka N" (1-based).
    #[must_use]
    pub fn label(&self) -> String {
        match self.name.as_deref().map(str::trim) {
            Some(n) if !n.is_empty() && self.binding.name_allowed() => n.to_string(),
            _ => format!("Ścieżka {}", self.ordinal + 1),
        }
    }

    /// One-line technical description for tooltips and reports.
    #[must_use]
    pub fn describe(&self) -> String {
        format!(
            "{} · {} · {} kan. · {} Hz",
            self.label(),
            self.codec,
            self.channels,
            self.sample_rate
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: Option<&str>) -> TrackInfo {
        TrackInfo {
            ordinal: 2,
            container_track_id: 4,
            name: name.map(str::to_string),
            codec: "aac".into(),
            channels: 2,
            sample_rate: 48_000,
            language: None,
            binding: Binding::Verified("test".into()),
        }
    }

    #[test]
    fn label_is_the_container_name_or_neutral_and_never_a_role_guess() {
        assert_eq!(info(Some("Chat")).label(), "Chat");
        assert_eq!(info(None).label(), "Ścieżka 3");
        assert_eq!(info(Some("  ")).label(), "Ścieżka 3");
        assert!(info(None).describe().contains("aac"));
        let mut unverified = info(Some("Chat"));
        unverified.binding = Binding::Unverified("no consistent mapping".into());
        assert_eq!(
            unverified.label(),
            "Ścieżka 3",
            "a track that could not be bound must not show a container name"
        );
        let mut rule = info(Some("Chat"));
        rule.binding = Binding::Rule("MP4 order rule".into());
        assert_eq!(rule.label(), "Chat");
    }

    #[test]
    fn frame_and_time_conversions_round_trip_on_the_grid() {
        assert_eq!(frame_of(HNS_PER_S), 48_000);
        assert_eq!(hns_of(48_000), HNS_PER_S);
        assert_eq!(frame_of(-5), 0);
        for f in [0u64, 480, 4800, 48_000 * 3600] {
            assert_eq!(frame_of(hns_of(f)), f);
        }
    }
}
