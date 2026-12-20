//! The exact cut of a Save Clip (Task 050): which pictures and which audio samples belong to `[T - X, T)`, and which fragments are copied, which are cut.
//!
//! Pure functions of integers only, so every rule is unit-tested and mutation-tested without starting a process.
//!
//! **Frozen frame rule.** The picture of slot `n` is shown from `n / fps`. It belongs to the clip iff `lo <= n / fps < hi` where `[lo, hi)` is the window the buffer
//! model resolved (`[T - X, T)` clipped to what exists): `n` in `[ceil(lo * fps), ceil(hi * fps) - 1]`. For a whole number of seconds the clip always has exactly
//! `X * fps` pictures, and the last qualifying picture is kept (nothing after `T` is added). **Audio** of every track starts at the first picture and ends at
//! `min((last + 1) * samples_per_slot, ceil(hi * rate))`, so no sample after `T` is ever taken.
//!
//! **Codec delay.** The AAC encoder of the buffer delays the signal by [`PRIMING`] samples: true sample `k` sits at decoded sample `k + PRIMING` counted from the
//! first packet of the session. A decoder needs the packet before the first wanted one to rebuild it exactly (overlap-add), the *pre-roll*.

use std::fmt;

/// Samples of encoder delay (the AAC frame length).
pub const PRIMING: u64 = 1024;

/// What the plan needs to know about one buffer fragment (all in whole units, no times).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FragMeta {
    /// Slot (picture number) of the first picture.
    pub slot0: u64,
    /// Pictures in the fragment.
    pub frames: u32,
    /// Decoded-sample position (session start = 0, priming included) of the first audio packet.
    pub audio_sample0: u64,
    /// Decoded samples the audio packets of the fragment hold.
    pub audio_samples: u64,
}

impl FragMeta {
    #[must_use]
    pub fn end_slot(&self) -> u64 {
        self.slot0 + u64::from(self.frames)
    }
    #[must_use]
    pub fn audio_end(&self) -> u64 {
        self.audio_sample0 + self.audio_samples
    }
}

/// What happens to one fragment of the clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece {
    /// Copied unchanged: every picture of it is in the clip.
    Copy,
    /// Re-encoded from the picture `from` to the picture `to` of the fragment (inclusive, counted inside the fragment): a new IDR starts at `from`.
    Cut { from: u32, to: u32 },
}

/// The audio part of a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioPlan {
    /// Index (into the fragment list the plan was made from) of the first fragment to decode, and of the last.
    pub first: usize,
    pub last: usize,
    /// First and one-past-last decoded sample to keep, counted from the first sample decoded from fragment `first`.
    pub trim_start: u64,
    pub trim_end: u64,
    /// The true samples (session axis) the clip's audio covers.
    pub true_start: u64,
    pub true_end: u64,
    /// The packet before the first wanted one was available (exact rebuild); `false` = the first packet of the decode may be inexact.
    pub preroll: bool,
    /// Samples at the end that the available fragments could not provide (the next fragment had not arrived); 0 = complete.
    pub tail_missing: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub first_slot: u64,
    pub last_slot: u64,
    /// `(index into the fragment list, piece)` in clip order.
    pub pieces: Vec<(usize, Piece)>,
    pub audio: AudioPlan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    EmptyWindow,
    NoFragment,
    /// The fragments are not contiguous (a gap inside the window).
    Gap,
    BadRate,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PlanError::EmptyWindow => "window-empty",
            PlanError::NoFragment => "no-fragment-for-window",
            PlanError::Gap => "gap-inside-window",
            PlanError::BadRate => "bad-rate",
        })
    }
}

/// `ceil(a * b / 1_000_000)` without overflow.
#[must_use]
pub fn ceil_us(a: u64, b: u64) -> u64 {
    let v = (u128::from(a) * u128::from(b)).div_ceil(1_000_000);
    u64::try_from(v).unwrap_or(u64::MAX)
}

/// The pictures of the window `[lo_us, hi_us)`: `(first, last)` inclusive, `None` when the window holds no picture start.
#[must_use]
pub fn frame_range(lo_us: u64, hi_us: u64, fps: u64) -> Option<(u64, u64)> {
    let first = ceil_us(lo_us, fps);
    let end = ceil_us(hi_us, fps);
    if end <= first {
        return None;
    }
    Some((first, end - 1))
}

/// Plans the clip. `frags` must be ordered, contiguous in slots, and hold every fragment that overlaps the window; fragments before the first picture's
/// fragment are used as audio pre-roll, a fragment after the last picture's as audio post-roll.
pub fn make_plan(
    lo_us: u64,
    hi_us: u64,
    fps: u64,
    rate: u64,
    frags: &[FragMeta],
) -> Result<Plan, PlanError> {
    if fps == 0 || rate == 0 || !rate.is_multiple_of(fps) {
        return Err(PlanError::BadRate);
    }
    let (a, b) = frame_range(lo_us, hi_us, fps).ok_or(PlanError::EmptyWindow)?;
    // an end of the window that no fragment holds, while other fragments overlap the window, is a hole in the history, not an absent history
    let missing = || {
        if frags.iter().any(|f| f.end_slot() > a && f.slot0 <= b) {
            PlanError::Gap
        } else {
            PlanError::NoFragment
        }
    };
    let first = frags
        .iter()
        .position(|f| f.slot0 <= a && a < f.end_slot())
        .ok_or_else(missing)?;
    let last = frags
        .iter()
        .position(|f| f.slot0 <= b && b < f.end_slot())
        .ok_or_else(missing)?;
    if last < first {
        return Err(PlanError::NoFragment);
    }
    for w in frags[first..=last].windows(2) {
        if w[0].end_slot() != w[1].slot0 {
            return Err(PlanError::Gap);
        }
    }
    let mut pieces = Vec::new();
    for (i, f) in frags.iter().enumerate().take(last + 1).skip(first) {
        let from = a.max(f.slot0) - f.slot0;
        let to = b.min(f.end_slot() - 1) - f.slot0;
        let whole = from == 0 && to == u64::from(f.frames) - 1;
        pieces.push((
            i,
            if whole {
                Piece::Copy
            } else {
                Piece::Cut {
                    from: from as u32,
                    to: to as u32,
                }
            },
        ));
    }
    // audio: true samples [S, E) on the session axis
    let per_slot = rate / fps;
    let s = a * per_slot;
    let e = ((b + 1) * per_slot).min(ceil_us(hi_us, rate));
    let want_start = s + PRIMING; // decoded-sample positions
    let want_end = e + PRIMING;
    // the pre-roll: the fragment before the first picture's one, when it is contiguous in audio
    let mut afirst = first;
    let mut preroll = false;
    if first > 0 && frags[first - 1].audio_end() == frags[first].audio_sample0 {
        afirst = first - 1;
        preroll = true;
    }
    // the first packet of the decode is inexact unless there is something before it; with a pre-roll fragment the first wanted sample is always later
    let base = frags[afirst].audio_sample0;
    if want_start < base {
        return Err(PlanError::NoFragment);
    }
    let trim_start = want_start - base;
    let preroll_ok = preroll || base == 0 || trim_start >= PRIMING;
    let mut alast = last;
    // post-roll: the delay pushes the last wanted samples into the next fragment when T is within one packet of the end of the fragment
    if want_end > frags[alast].audio_end()
        && alast + 1 < frags.len()
        && frags[alast].audio_end() == frags[alast + 1].audio_sample0
    {
        alast += 1;
    }
    let have_end = frags[alast].audio_end();
    let tail_missing = want_end.saturating_sub(have_end);
    let trim_end = want_end.min(have_end) - base;
    Ok(Plan {
        first_slot: a,
        last_slot: b,
        pieces,
        audio: AudioPlan {
            first: afirst,
            last: alast,
            trim_start,
            trim_end,
            true_start: s,
            true_end: e - tail_missing,
            preroll: preroll_ok,
            tail_missing,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FPS: u64 = 60;
    const RATE: u64 = 48_000;

    /// Fragments as the real encoder makes them: 60 pictures each, audio packets of 1024 samples cut at the first packet at or after the second boundary.
    fn frags(n: u64) -> Vec<FragMeta> {
        let mut v = Vec::new();
        let mut audio = 0u64;
        for k in 0..n {
            let end_packets = ((k + 1) * RATE).div_ceil(1024);
            let samples = end_packets * 1024 - audio;
            v.push(FragMeta {
                slot0: k * 60,
                frames: 60,
                audio_sample0: audio,
                audio_samples: samples,
            });
            audio += samples;
        }
        v
    }

    const S: u64 = 1_000_000;

    #[test]
    fn the_ideal_axis_gives_exactly_the_frames_of_the_order() {
        // T1 = 310.500 s, X = 300 s -> frames 630..=18629 (18000 frames); T2 = 320.5 s -> 1230..=19229
        assert_eq!(
            frame_range(10_500_000, 310_500_000, FPS),
            Some((630, 18_629))
        );
        assert_eq!(
            frame_range(20_500_000, 320_500_000, FPS),
            Some((1_230, 19_229))
        );
    }

    #[test]
    fn a_whole_number_of_seconds_always_has_exactly_x_times_fps_frames() {
        for t in [
            309_999_999u64,
            310_000_000,
            310_000_001,
            310_008_333,
            310_008_334,
            310_016_667,
            310_500_000,
            310_491_666,
            310_499_999,
        ] {
            // [T - 300 s, T): always exactly 18000 pictures, for any instant, also between two pictures
            let (a, b) = frame_range(t - 300 * S, t, FPS).expect("range");
            assert_eq!(b - a + 1, 18_000, "T = {t}");
            let (a, b) = frame_range(t - 5 * S, t, FPS).expect("range");
            assert_eq!(b - a + 1, 300, "T = {t}");
        }
    }

    #[test]
    fn a_picture_belongs_to_the_clip_iff_its_start_lies_in_the_window() {
        // T = 10.0083 s: the picture that starts at 10.0000 s is the last one, the picture at 10.01667 s starts after T
        let (_, b) = frame_range(5 * S, 10_008_300, FPS).expect("range");
        assert_eq!(b, 600);
        // exactly on the boundary: the picture that starts AT T is not in, the one that starts at T - X is in
        let (a, b) = frame_range(5 * S, 10 * S, FPS).expect("range");
        assert_eq!((a, b), (300, 599));
        // an instant between two pictures: the first picture starts after T - X
        let (a, _) = frame_range(5_000_001, 10 * S, FPS).expect("range");
        assert_eq!(a, 301);
        assert_eq!(frame_range(10 * S, 10 * S, FPS), None);
        assert_eq!(
            frame_range(10_000_001, 10_010_000, FPS),
            None,
            "no picture starts inside"
        );
    }

    #[test]
    fn a_window_inside_two_fragments_is_cut_at_both_ends_and_copies_the_middle() {
        let f = frags(8);
        // 2.5 s .. 6.5 s -> pictures 150..=389 : fragments 2 (cut from 30), 3, 4 (copy), 5 (copy), 6 (cut to 29)
        let p = make_plan(2_500_000, 6_500_000, FPS, RATE, &f).expect("plan");
        assert_eq!((p.first_slot, p.last_slot), (150, 389));
        assert_eq!(
            p.pieces,
            vec![
                (2, Piece::Cut { from: 30, to: 59 }),
                (3, Piece::Copy),
                (4, Piece::Copy),
                (5, Piece::Copy),
                (6, Piece::Cut { from: 0, to: 29 }),
            ]
        );
        // fragment-aligned window: nothing is re-encoded
        let p = make_plan(3 * S, 6 * S, FPS, RATE, &f).expect("plan");
        assert!(p.pieces.iter().all(|(_, pc)| *pc == Piece::Copy));
        assert_eq!(p.pieces.len(), 3);
        // a window inside one fragment: one cut
        let p = make_plan(3_100_000, 3_400_000, FPS, RATE, &f).expect("plan");
        assert_eq!(p.pieces, vec![(3, Piece::Cut { from: 6, to: 23 })]);
    }

    #[test]
    fn the_audio_starts_at_the_first_picture_ends_before_t_and_allows_for_the_codec_delay() {
        let f = frags(8);
        let p = make_plan(2_500_000, 6_500_000, FPS, RATE, &f).expect("plan");
        // first picture 150 -> true sample 150 * 800; last picture 389 -> end (390 * 800) = 6.5 s * 48000
        assert_eq!(p.audio.true_start, 120_000);
        assert_eq!(p.audio.true_end, 312_000);
        assert_eq!(p.audio.true_end - p.audio.true_start, 192_000);
        assert!(
            p.audio.preroll,
            "the fragment before the first picture's one is the pre-roll"
        );
        assert_eq!(p.audio.first, 1);
        let base = f[1].audio_sample0;
        assert_eq!(p.audio.trim_start, 120_000 + PRIMING - base);
        assert_eq!(p.audio.trim_end - p.audio.trim_start, 192_000);
        // T not on a picture: no audio sample after T
        let p = make_plan(2_500_000, 6_508_300, FPS, RATE, &f).expect("plan");
        assert_eq!(p.last_slot, 390);
        assert_eq!(
            p.audio.true_end,
            6_508_300 * 48 / 1000 + u64::from(6_508_300 * 48 % 1000 != 0)
        );
        assert!(p.audio.true_end <= 391 * 800);
    }

    #[test]
    fn without_a_previous_fragment_the_first_packet_may_be_inexact_unless_it_is_not_needed() {
        let f = frags(8);
        // a window that starts at the very beginning of the session: the priming is the pre-roll
        let p = make_plan(0, 2 * S, FPS, RATE, &f).expect("plan");
        assert!(p.audio.preroll);
        // a window that starts at a fragment boundary of the OLDEST fragment: the first wanted packet is the first packet of the decode
        let oldest = &f[3..];
        let p = make_plan(3 * S, 5 * S, FPS, RATE, oldest).expect("plan");
        assert!(!p.audio.preroll, "no packet before the first one");
    }

    #[test]
    fn the_end_of_the_clip_needs_the_next_fragment_when_t_is_within_one_packet_of_the_end() {
        let f = frags(8);
        // the clip ends exactly at 6.0 s: the delay puts its last 1024 samples into the next fragment
        let p = make_plan(3 * S, 6 * S, FPS, RATE, &f).expect("plan");
        assert_eq!(p.audio.last, 6, "post-roll fragment");
        assert_eq!(p.audio.tail_missing, 0);
        // the next fragment has not arrived: the clip is shorter by what is missing, and says so
        let p = make_plan(3 * S, 6 * S, FPS, RATE, &f[..6]).expect("plan");
        assert_eq!(p.audio.last, 5);
        assert!(p.audio.tail_missing > 0 && p.audio.tail_missing <= PRIMING);
        assert_eq!(p.audio.true_end, 6 * RATE - p.audio.tail_missing);
    }

    #[test]
    fn errors_are_explicit() {
        let f = frags(4);
        assert_eq!(
            make_plan(2 * S, 2 * S, FPS, RATE, &f),
            Err(PlanError::EmptyWindow)
        );
        assert_eq!(
            make_plan(10 * S, 11 * S, FPS, RATE, &f),
            Err(PlanError::NoFragment)
        );
        let mut holey = f.clone();
        holey.remove(1);
        assert_eq!(
            make_plan(S / 2, 3 * S, FPS, RATE, &holey),
            Err(PlanError::Gap)
        );
        // the fragment that holds the first picture is missing while later ones exist: a hole
        assert_eq!(
            make_plan(S / 2, 3 * S, FPS, RATE, &holey[1..]),
            Err(PlanError::Gap)
        );
        let mut holey_end = f.clone();
        holey_end.remove(2);
        assert_eq!(
            make_plan(S / 2, 3 * S, FPS, RATE, &holey_end),
            Err(PlanError::Gap)
        );
        assert_eq!(make_plan(0, S, 7, RATE, &f), Err(PlanError::BadRate));
    }
}
