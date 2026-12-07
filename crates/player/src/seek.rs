//! Seek semantics and the timeline contract used by the player and (later) by the editor. Pure, backend independent, no `unsafe`.
//!
//! Two families of seek exist and they are never mixed up silently:
//!
//! * [`SeekMode::Fast`] — for scrubbing: the first frame the backend delivers after the seek, which is the nearest random-access point **at or before**
//!   the target (a key frame). Its time may be far before the target; the result says so ([`SeekOutcome::Landed`] with the real PTS).
//! * [`SeekMode::ExactAtOrAfter`] — the **first frame whose presentation timestamp (PTS) is not earlier than the target**. This is the boundary
//!   semantics for cutting: "the first frame of the fragment starting at `t`". If no such frame exists (target after the last frame) the result is
//!   [`SeekOutcome::NoFrameAtOrAfter`], never an earlier frame in disguise.
//! * [`SeekMode::ExactInEffect`] — the frame **in effect at the target**: the last frame whose PTS is not later than the target (what a viewer sees
//!   at that instant). If the target is before the first frame there is none: the first frame is delivered and the result says
//!   [`SeekOutcome::BeforeFirstFrame`].
//!
//! Times are `i64` in units of 100 ns on the media timeline (PTS, not DTS: backends deliver frames in presentation order and the selector assumes
//! presentation order; B-frame reordering and DTS are the demuxer's concern and are verified against an independent reference in the tests of the
//! backend crate). Nothing here assumes a constant frame rate: no nominal fps is consulted.

/// Rounding tolerance of every comparison against the target: 1 µs. Container time bases such as 1/90000 s do not divide 100 ns, so a target
/// computed from a reference PTS (printed with microsecond precision) can differ from the backend's PTS by a few units; "not earlier than the target"
/// therefore means `pts + EXACT_TOLERANCE_HNS >= target` and "not later than the target" means `pts <= target + EXACT_TOLERANCE_HNS`.
pub const EXACT_TOLERANCE_HNS: i64 = 10;

fn not_earlier(pts: i64, target: i64) -> bool {
    pts + EXACT_TOLERANCE_HNS >= target
}

fn not_later(pts: i64, target: i64) -> bool {
    pts <= target + EXACT_TOLERANCE_HNS
}

/// Which frame a seek must deliver first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekMode {
    /// Nearest random-access point at or before the target (scrubbing).
    Fast,
    /// First frame with PTS >= target (cut boundary).
    ExactAtOrAfter,
    /// Last frame with PTS <= target (the frame on screen at that time).
    ExactInEffect,
}

impl SeekMode {
    /// Whether frames before the target have to be decoded and discarded/held (more work than a fast seek).
    pub fn is_exact(self) -> bool {
        !matches!(self, SeekMode::Fast)
    }
}

/// How a finished seek relates to the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekOutcome {
    /// The delivered frame has exactly the target PTS (within [`EXACT_TOLERANCE_HNS`]).
    Exact,
    /// The mode's rule was satisfied by a frame whose PTS differs from the target.
    Satisfied,
    /// `Fast` only: the frame delivered is the first one after the random-access point (its PTS is reported).
    Landed,
    /// `ExactInEffect`: the target is before the first frame; the first frame was delivered instead (explicitly not "in effect").
    BeforeFirstFrame,
    /// `ExactAtOrAfter`: no frame exists at or after the target (end of stream). No frame was delivered.
    NoFrameAtOrAfter,
    /// `ExactInEffect`: the stream ended with no frame after the target; the last earlier frame (still in effect) was delivered.
    InEffectAtEnd,
    /// Exact modes (Task 022, L-150): refused, no frame delivered. The stream refreshes gradually (recovery points instead of IDR pictures), the decoder
    /// does not honour them after a seek, and no bounded correct way to the exact picture exists for this target. A wrong picture is never shown as exact.
    ExactUnavailable,
}

/// The result of one seek, for tests, the UI and the editor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeekReport {
    /// Requested time (100 ns).
    pub target: i64,
    /// Requested mode.
    pub mode: SeekMode,
    /// PTS of the delivered frame, `None` when no frame was delivered.
    pub frame_pts: Option<i64>,
    /// Outcome class.
    pub outcome: SeekOutcome,
    /// Frames decoded after the seek point and dropped (or superseded while holding) before the delivered one.
    pub frames_skipped: u32,
    /// Wall time from the request to the delivery (ms).
    pub elapsed_ms: f64,
}

impl SeekReport {
    /// Signed deviation `frame_pts - target` in milliseconds, `None` if no frame.
    pub fn deviation_ms(&self) -> Option<f64> {
        self.frame_pts.map(|p| (p - self.target) as f64 / 1e4)
    }
}

/// What the decoding loop must do with the frame it has just read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Discard the frame.
    Drop,
    /// Keep this frame as the "in effect" candidate (drops the previously held one).
    Hold,
    /// Deliver this frame; the seek is finished.
    Emit,
    /// Deliver the held frame first, then this one (it is the next frame in presentation order); the seek is finished.
    EmitHeldThenThis,
}

/// Decides, frame by frame in presentation order, which frame ends a seek. Holds no frames itself: the caller keeps at most ONE held frame
/// (bounded memory) when [`Step::Hold`] is returned.
#[derive(Debug, Clone)]
pub struct SeekSelector {
    mode: SeekMode,
    target: i64,
    held: Option<i64>,
    skipped: u32,
    done: bool,
}

impl SeekSelector {
    /// A selector for one seek.
    pub fn new(mode: SeekMode, target: i64) -> Self {
        SeekSelector {
            mode,
            target,
            held: None,
            skipped: 0,
            done: false,
        }
    }

    /// Feeds the PTS of the next frame in presentation order.
    pub fn push(&mut self, pts: i64) -> Step {
        debug_assert!(!self.done, "push after the seek finished");
        match self.mode {
            SeekMode::Fast => {
                self.done = true;
                Step::Emit
            }
            SeekMode::ExactAtOrAfter => {
                if not_earlier(pts, self.target) {
                    self.done = true;
                    Step::Emit
                } else {
                    self.skipped += 1;
                    Step::Drop
                }
            }
            SeekMode::ExactInEffect => {
                if not_later(pts, self.target) {
                    if self.held.replace(pts).is_some() {
                        self.skipped += 1;
                    }
                    Step::Hold
                } else {
                    self.done = true;
                    if self.held.is_some() {
                        Step::EmitHeldThenThis
                    } else {
                        Step::Emit
                    }
                }
            }
        }
    }

    /// The stream ended. Returns the PTS of the frame to deliver from the held one (if any).
    pub fn end_of_stream(&mut self) -> Option<i64> {
        self.done = true;
        match self.mode {
            SeekMode::ExactInEffect => self.held,
            _ => None,
        }
    }

    /// Builds the report for the frame that was finally delivered first.
    /// `delivered` is the PTS of the first delivered frame (`None` if nothing was delivered), `at_end` tells that it came from [`Self::end_of_stream`].
    pub fn report(&self, delivered: Option<i64>, at_end: bool, elapsed_ms: f64) -> SeekReport {
        let outcome = match (self.mode, delivered) {
            (_, None) => SeekOutcome::NoFrameAtOrAfter,
            (SeekMode::Fast, Some(_)) => SeekOutcome::Landed,
            (SeekMode::ExactInEffect, Some(p)) if !not_later(p, self.target) => {
                SeekOutcome::BeforeFirstFrame
            }
            (SeekMode::ExactInEffect, Some(_)) if at_end => SeekOutcome::InEffectAtEnd,
            (_, Some(p)) if (p - self.target).abs() <= EXACT_TOLERANCE_HNS => SeekOutcome::Exact,
            (_, Some(_)) => SeekOutcome::Satisfied,
        };
        SeekReport {
            target: self.target,
            mode: self.mode,
            frame_pts: delivered,
            outcome,
            frames_skipped: self.skipped,
            elapsed_ms,
        }
    }
}

/// Reference implementation on a complete, sorted list of PTS (used by tests and by the scenario evaluator against an independent reference such as
/// `ffprobe`): index of the frame the mode must deliver, `None` when none exists.
pub fn expected_frame(pts_sorted: &[i64], target: i64, mode: SeekMode) -> Option<usize> {
    match mode {
        SeekMode::Fast => None, // depends on the key-frame layout, not derivable from PTS alone
        SeekMode::ExactAtOrAfter => pts_sorted.iter().position(|&p| not_earlier(p, target)),
        SeekMode::ExactInEffect => {
            let n = pts_sorted
                .iter()
                .take_while(|&&p| not_later(p, target))
                .count();
            if n == 0 {
                if pts_sorted.is_empty() { None } else { Some(0) }
            } else {
                Some(n - 1)
            }
        }
    }
}

/// Timeline facts about an opened clip that an editor needs (backend independent). All times in 100 ns on the **source** timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipTimeline {
    /// Container duration (0 when unknown).
    pub duration: i64,
    /// PTS of the first video frame (the video may start after 0).
    pub first_video_pts: Option<i64>,
    /// Nominal frame period when the container states one (informational only: VFR content has no single period).
    pub nominal_frame_period: Option<i64>,
    /// Audio tracks: stable identity and the offset of the first audio sample relative to the clip start.
    pub audio: Vec<AudioTrackTime>,
}

/// One audio track on the timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioTrackTime {
    /// Stable identifier within the clip (container track id when verified, otherwise `ordinal:<n>`); never a role.
    pub id: String,
    /// Offset of the first sample relative to the clip start (100 ns). `None` = the backend does not report it yet (never a guessed `0`).
    pub start_offset: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 10_000;

    fn run(mode: SeekMode, target: i64, pts: &[i64]) -> (Option<i64>, SeekReport) {
        let mut s = SeekSelector::new(mode, target);
        let mut held: Option<i64> = None;
        let mut delivered = None;
        let mut at_end = false;
        for &p in pts {
            match s.push(p) {
                Step::Drop => {}
                Step::Hold => held = Some(p),
                Step::Emit => {
                    delivered = Some(p);
                    break;
                }
                Step::EmitHeldThenThis => {
                    delivered = held;
                    break;
                }
            }
        }
        if delivered.is_none()
            && let Some(h) = s.end_of_stream()
        {
            delivered = Some(h);
            at_end = true;
        }
        (delivered, s.report(delivered, at_end, 0.0))
    }

    fn cfr(n: usize, period: i64) -> Vec<i64> {
        (0..n as i64).map(|i| i * period).collect()
    }

    #[test]
    fn at_or_after_on_cfr_is_first_frame_not_earlier_than_target() {
        let pts = cfr(100, 333_333);
        // exactly on a frame
        let (d, r) = run(SeekMode::ExactAtOrAfter, 30 * 333_333, &pts);
        assert_eq!(d, Some(30 * 333_333));
        assert_eq!(r.outcome, SeekOutcome::Exact);
        // 5 µs after a frame -> the NEXT frame (never the earlier one)
        let (d, r) = run(SeekMode::ExactAtOrAfter, 30 * 333_333 + 50, &pts);
        assert_eq!(d, Some(31 * 333_333));
        assert_eq!(r.outcome, SeekOutcome::Satisfied);
        assert!(r.deviation_ms().unwrap() > 0.0);
        // within the 1 µs tolerance counts as exact
        let (_, r) = run(SeekMode::ExactAtOrAfter, 30 * 333_333 - 5, &pts);
        assert_eq!(r.outcome, SeekOutcome::Exact);
    }

    #[test]
    fn in_effect_is_last_frame_not_later_than_target() {
        let pts = cfr(100, 333_333);
        let (d, r) = run(SeekMode::ExactInEffect, 30 * 333_333 + 200_000, &pts);
        assert_eq!(d, Some(30 * 333_333));
        assert_eq!(r.outcome, SeekOutcome::Satisfied);
        assert!(r.deviation_ms().unwrap() < 0.0);
        let (d, r) = run(SeekMode::ExactInEffect, 31 * 333_333 - 50, &pts);
        assert_eq!(
            d,
            Some(30 * 333_333),
            "5 µs before a frame: still the earlier one"
        );
        assert_eq!(r.outcome, SeekOutcome::Satisfied);
        let (d, r) = run(SeekMode::ExactInEffect, 31 * 333_333, &pts);
        assert_eq!(d, Some(31 * 333_333));
        assert_eq!(r.outcome, SeekOutcome::Exact);
    }

    #[test]
    fn target_before_first_frame_and_after_last_frame_are_explicit() {
        // the video starts 400 ms after the clip start (edit list / offset)
        let pts: Vec<i64> = cfr(50, 166_667).iter().map(|p| p + 400 * MS).collect();
        let (d, r) = run(SeekMode::ExactAtOrAfter, 100 * MS, &pts);
        assert_eq!(
            d,
            Some(400 * MS),
            "at-or-after a target before the first frame is the first frame"
        );
        assert_eq!(r.outcome, SeekOutcome::Satisfied);
        let (d, r) = run(SeekMode::ExactInEffect, 100 * MS, &pts);
        assert_eq!(d, Some(400 * MS));
        assert_eq!(
            r.outcome,
            SeekOutcome::BeforeFirstFrame,
            "no frame is in effect before the first one: said explicitly"
        );
        // after the last frame
        let last = *pts.last().unwrap();
        let (d, r) = run(SeekMode::ExactAtOrAfter, last + 50, &pts);
        assert_eq!(d, None, "no frame at or after: nothing is substituted");
        assert_eq!(r.outcome, SeekOutcome::NoFrameAtOrAfter);
        let (d, r) = run(SeekMode::ExactInEffect, last + 50 * MS, &pts);
        assert_eq!(d, Some(last));
        assert_eq!(r.outcome, SeekOutcome::InEffectAtEnd);
        // exactly the last frame is delivered by at-or-after
        let (d, r) = run(SeekMode::ExactAtOrAfter, last, &pts);
        assert_eq!((d, r.outcome), (Some(last), SeekOutcome::Exact));
    }

    #[test]
    fn vfr_gaps_are_handled_without_a_nominal_frame_rate() {
        // 60 fps with every third frame missing, then a 700 ms stall
        let mut pts: Vec<i64> = cfr(60, 166_667)
            .into_iter()
            .filter(|p| (p / 166_667) % 3 != 1)
            .collect();
        let base = *pts.last().unwrap();
        pts.extend([base + 7_000_000, base + 7_166_667, base + 7_333_334]);
        for target in [
            0,
            1,
            166_667,
            250_000,
            5_000_000,
            base + 3_000_000,
            base + 7_000_000,
            base + 7_200_000,
        ] {
            for mode in [SeekMode::ExactAtOrAfter, SeekMode::ExactInEffect] {
                let (d, _) = run(mode, target, &pts);
                let want = expected_frame(&pts, target, mode).map(|i| pts[i]);
                assert_eq!(d, want, "{mode:?} target {target}");
            }
        }
        // a target inside the stall: at-or-after jumps over the gap, in-effect holds the frame before it
        let (d, _) = run(SeekMode::ExactAtOrAfter, base + 3_000_000, &pts);
        assert_eq!(d, Some(base + 7_000_000));
        let (d, _) = run(SeekMode::ExactInEffect, base + 3_000_000, &pts);
        assert_eq!(d, Some(base));
    }

    #[test]
    fn leading_frames_before_the_random_access_point_are_skipped() {
        // After a seek to a key frame the decoder may output frames that precede it in presentation order (open GOP / B-frames); they are < target.
        let pts = [880 * MS, 913 * MS, 946 * MS, 980 * MS, 1013 * MS, 1046 * MS];
        let (d, r) = run(SeekMode::ExactAtOrAfter, 1_000 * MS, &pts);
        assert_eq!(d, Some(1013 * MS));
        assert_eq!(r.frames_skipped, 4);
        let (d, r) = run(SeekMode::ExactInEffect, 1_000 * MS, &pts);
        assert_eq!(d, Some(980 * MS));
        assert_eq!(
            r.frames_skipped, 3,
            "superseded held frames are counted; only one frame is ever held"
        );
    }

    #[test]
    fn fast_mode_delivers_the_first_frame_whatever_its_time() {
        let pts = [500 * MS, 533 * MS];
        let (d, r) = run(SeekMode::Fast, 5_000 * MS, &pts);
        assert_eq!((d, r.outcome), (Some(500 * MS), SeekOutcome::Landed));
        assert!(
            r.deviation_ms().unwrap() < -4000.0,
            "the deviation is reported, not hidden"
        );
    }

    #[test]
    fn selector_matches_the_reference_on_exhaustive_small_cases() {
        let pts: Vec<i64> = vec![0, 100, 250, 260, 900, 1000];
        for target in -10..1100 {
            for mode in [SeekMode::ExactAtOrAfter, SeekMode::ExactInEffect] {
                let (d, _) = run(mode, target, &pts);
                assert_eq!(
                    d,
                    expected_frame(&pts, target, mode).map(|i| pts[i]),
                    "{mode:?} {target}"
                );
            }
        }
    }
}
