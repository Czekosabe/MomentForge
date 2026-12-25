//! The bounded correction loop of a size-limited export.
//!
//! One file is encoded to its own temporary file, the file is CLOSED, its real size in bytes is read, and only then does this controller decide:
//! accept (size ≤ limit), retry with a lower video bit rate, or give up with a reason. At most [`crate::request::MAX_ATTEMPTS`] encodes are ever
//! made for one file (a smaller number can be requested, a larger one cannot). The loop changes ONLY the video bit rate: never the container, the
//! codec, the resolution, the frame rate or the number of audio tracks (a trade-off of that kind is proposed to the person, not made for them).
//!
//! Correction rule: the encoder is assumed to produce a size that is proportional to the requested rate in the small range between two attempts. With
//! the measured non-video part of the file (`actual − video payload`, or the budget's estimate when the payload could not be measured), the next
//! request is `used × (limit − non_video) × (1 − margin) / video_actual`. The margin grows with the attempt number (2 % after the first encode, 5 %
//! after the second) because the proportionality is itself only approximate; each retry therefore costs a little more quality and a better chance.
//! A retry request is always STRICTLY lower than the previous one, so the loop cannot oscillate.
use crate::lang::MsgLang;

/// Margin kept below the limit after the n-th failed attempt (thousandths).
const MARGIN_PERMILLE: [u32; 2] = [20, 50];

/// One finished encode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempt {
    /// 1-based number.
    pub number: u8,
    /// Video bit rate that was requested (kbit/s).
    pub video_kbps: u32,
    /// Measured size of the closed file (bytes).
    pub actual_bytes: u64,
}

/// What to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The file is within the limit: publish it (after the usual verification).
    Accept,
    /// Encode again with this video bit rate (kbit/s).
    Retry {
        /// Next video bit rate.
        video_kbps: u32,
    },
    /// No acceptable file will be produced.
    GiveUp(GiveUp),
}

/// Why the loop ended without a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GiveUp {
    /// All allowed encodes were made and the last file is still above the limit.
    AttemptsExhausted {
        /// Size of the last file.
        last_bytes: u64,
        /// The limit.
        limit_bytes: u64,
        /// What the last attempt would need to be, estimated (kbit/s), if it is above the minimum.
        needed_video_kbps: u32,
    },
    /// The video rate needed to fit is below the lowest worth encoding.
    BelowMinimumQuality {
        /// The rate that would be needed (kbit/s).
        needed_video_kbps: u32,
        /// The minimum.
        min_video_kbps: u32,
    },
    /// The measured file does not behave as a function of the requested rate (no video payload, or no decrease possible).
    NoProgress,
    /// The encoder ignored a clearly lower rate: the picture did not get smaller although the requested rate fell by more than 15 %. Another attempt
    /// would only repeat the result (typical for a hardware encoder on very noisy pictures: it has a lowest rate it can reach).
    EncoderFloor {
        /// Size of the last file.
        last_bytes: u64,
        /// The limit.
        limit_bytes: u64,
        /// The picture rate the encoder really produced in the last attempt is not known here; the requested rate of the last attempt (kbit/s).
        last_requested_kbps: u32,
    },
}

impl GiveUp {
    /// Text for the person, with what to change (nothing is changed for them).
    #[must_use]
    pub fn explain(&self) -> String {
        self.explain_in(MsgLang::Pl)
    }

    /// [`GiveUp::explain`] in the language the caller names.
    #[must_use]
    pub fn explain_in(&self, lang: MsgLang) -> String {
        if lang == MsgLang::En {
            return self.english();
        }
        match self {
            GiveUp::AttemptsExhausted { last_bytes, limit_bytes, needed_video_kbps } => format!(
                "Po wszystkich dozwolonych próbach plik ma {last_bytes} B, a limit to {limit_bytes} B (o {} B za dużo). Nie opublikowano żadnego pliku. Żeby się zmieścić, potrzebny byłby bitrate obrazu ok. {needed_video_kbps} kbit/s; zmień ustawienia (nic nie zostało zmienione za Ciebie): zwiększ limit do co najmniej ok. {last_bytes} B, obniż rozdzielczość lub FPS, wybierz inny kodek (np. HEVC, jeśli jest dostępny), zmniejsz bitrate audio, wyłącz część ścieżek audio albo skróć film.",
                last_bytes.saturating_sub(*limit_bytes)
            ),
            GiveUp::BelowMinimumQuality { needed_video_kbps, min_video_kbps } => format!(
                "Żeby zmieścić się w limicie, obraz musiałby mieć ok. {needed_video_kbps} kbit/s, a najmniej sensowny bitrate to {min_video_kbps} kbit/s. Nie opublikowano żadnego pliku. Zmień ustawienia (nic nie zostało zmienione za Ciebie): zwiększ limit, obniż rozdzielczość lub FPS, wybierz inny kodek (np. HEVC, jeśli jest dostępny), zmniejsz bitrate audio, wyłącz część ścieżek audio albo skróć film."
            ),
            GiveUp::EncoderFloor { last_bytes, limit_bytes, last_requested_kbps } => format!(
                "Koder nie schodzi poniżej ok. {last_bytes} B (limit {limit_bytes} B, o {} B za dużo), choć poproszono go o {last_requested_kbps} kbit/s obrazu: kolejne próby dałyby ten sam wynik. Nie opublikowano żadnego pliku. Zmień ustawienia (nic nie zostało zmienione za Ciebie): zwiększ limit do co najmniej ok. {last_bytes} B, obniż rozdzielczość lub FPS, wybierz inny kodek (np. HEVC, jeśli jest dostępny), zmniejsz bitrate audio, wyłącz część ścieżek audio albo skróć film.",
                last_bytes.saturating_sub(*limit_bytes)
            ),
            GiveUp::NoProgress => "Nie da się dobrać bitrate: wynik nie zależy od ustawienia (brak obrazu w pliku?). Nie opublikowano żadnego pliku.".into(),
        }
    }
}

impl GiveUp {
    fn english(&self) -> String {
        const CHANGE: &str = "choose another codec (for example HEVC, if it is available), lower the audio bit rate, leave some audio tracks out or shorten the film.";
        match self {
            GiveUp::AttemptsExhausted { last_bytes, limit_bytes, needed_video_kbps } => format!(
                "After all allowed attempts the file has {last_bytes} B and the limit is {limit_bytes} B ({} B too much). No file was published. To fit, the picture would need a bit rate of about {needed_video_kbps} kbit/s; change the settings (nothing was changed for you): raise the limit to at least about {last_bytes} B, lower the resolution or the FPS, {CHANGE}",
                last_bytes.saturating_sub(*limit_bytes)
            ),
            GiveUp::BelowMinimumQuality { needed_video_kbps, min_video_kbps } => format!(
                "To fit the limit the picture would need about {needed_video_kbps} kbit/s and the lowest sensible bit rate is {min_video_kbps} kbit/s. No file was published. Change the settings (nothing was changed for you): raise the limit, lower the resolution or the FPS, {CHANGE}"
            ),
            GiveUp::EncoderFloor { last_bytes, limit_bytes, last_requested_kbps } => format!(
                "The encoder does not go below about {last_bytes} B (limit {limit_bytes} B, {} B too much) although it was asked for {last_requested_kbps} kbit/s of picture: more attempts would give the same result. No file was published. Change the settings (nothing was changed for you): raise the limit to at least about {last_bytes} B, lower the resolution or the FPS, {CHANGE}",
                last_bytes.saturating_sub(*limit_bytes)
            ),
            GiveUp::NoProgress => "No bit rate can be chosen: the result does not depend on the setting (no picture in the file?). No file was published.".into(),
        }
    }
}

/// The controller of ONE output file.
#[derive(Debug, Clone)]
pub struct SizeController {
    limit_bytes: u64,
    max_attempts: u8,
    min_video_kbps: u32,
    history: Vec<Attempt>,
}

impl SizeController {
    /// `max_attempts` is clamped to 1..=[`crate::request::MAX_ATTEMPTS`].
    #[must_use]
    pub fn new(limit_bytes: u64, max_attempts: u8, min_video_kbps: u32) -> Self {
        SizeController {
            limit_bytes,
            max_attempts: max_attempts.clamp(1, crate::request::MAX_ATTEMPTS),
            min_video_kbps,
            history: Vec::new(),
        }
    }

    /// Attempts finished so far.
    #[must_use]
    pub fn attempts(&self) -> &[Attempt] {
        &self.history
    }

    /// Records the encode that just finished and decides. `non_video_bytes` is the part of the file that is not picture (audio + container), measured
    /// when possible (`None` = unknown: then `estimated_non_video_bytes` is used).
    pub fn record(
        &mut self,
        video_kbps: u32,
        actual_bytes: u64,
        non_video_bytes: Option<u64>,
        estimated_non_video_bytes: u64,
    ) -> Decision {
        let number = u8::try_from(self.history.len() + 1).unwrap_or(u8::MAX);
        self.history.push(Attempt {
            number,
            video_kbps,
            actual_bytes,
        });
        if actual_bytes <= self.limit_bytes {
            return Decision::Accept;
        }
        let non_video = non_video_bytes
            .unwrap_or(estimated_non_video_bytes)
            .min(actual_bytes.saturating_sub(1));
        let video_actual = actual_bytes - non_video; // >= 1
        let room = self.limit_bytes.saturating_sub(non_video);
        let margin = MARGIN_PERMILLE[usize::from(number - 1).min(MARGIN_PERMILLE.len() - 1)];
        let target_video = u128::from(room) * u128::from(1000 - margin) / 1000;
        // next = used * target_video / video_actual (rounded down)
        // the encoder did not follow a clearly lower request: stop instead of repeating the same result
        if let Some(prev) = self
            .history
            .len()
            .checked_sub(2)
            .and_then(|i| self.history.get(i))
        {
            let prev_video = prev.actual_bytes.saturating_sub(non_video).max(1);
            if u64::from(video_kbps) * 100 <= u64::from(prev.video_kbps) * 85
                && u128::from(video_actual) * 100 >= u128::from(prev_video) * 97
            {
                return Decision::GiveUp(GiveUp::EncoderFloor {
                    last_bytes: actual_bytes,
                    limit_bytes: self.limit_bytes,
                    last_requested_kbps: video_kbps,
                });
            }
        }
        let next = u128::from(video_kbps) * target_video / u128::from(video_actual);
        let next = u32::try_from(next).unwrap_or(u32::MAX);
        if video_kbps == 0 || next >= video_kbps {
            return Decision::GiveUp(GiveUp::NoProgress);
        }
        if next < self.min_video_kbps {
            return Decision::GiveUp(GiveUp::BelowMinimumQuality {
                needed_video_kbps: next,
                min_video_kbps: self.min_video_kbps,
            });
        }
        if number >= self.max_attempts {
            return Decision::GiveUp(GiveUp::AttemptsExhausted {
                last_bytes: actual_bytes,
                limit_bytes: self.limit_bytes,
                needed_video_kbps: next,
            });
        }
        Decision::Retry { video_kbps: next }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hard limit is inclusive: N bytes are accepted, N + 1 are not (057B).
    #[test]
    fn the_limit_accepts_exactly_the_limit_and_refuses_one_byte_more() {
        let limit = 1_000_000;
        let mut at = SizeController::new(limit, 3, 100);
        assert_eq!(at.record(1_000, limit, None, 1_000), Decision::Accept);
        let mut over = SizeController::new(limit, 3, 100);
        assert_ne!(over.record(1_000, limit + 1, None, 1_000), Decision::Accept);
    }

    /// A model encoder: size = requested video bytes × `gain` (its systematic error) × `(1 + noise)` + non-video part; never below `floor` bytes of video.
    struct Model {
        gain: f64,
        noise: Vec<f64>,
        floor_video: u64,
        non_video: u64,
        duration_s: f64,
    }

    impl Model {
        fn encode(&self, attempt: usize, kbps: u32) -> u64 {
            let want = f64::from(kbps) * 125.0 * self.duration_s;
            let n = self.noise.get(attempt).copied().unwrap_or(0.0);
            let video = (want * self.gain * (1.0 + n)).max(self.floor_video as f64) as u64;
            video + self.non_video
        }
    }

    /// Runs the loop against the model like the executor would: returns (accepted size, attempts used, give-up).
    fn run(
        m: &Model,
        limit: u64,
        first_kbps: u32,
        max_attempts: u8,
        min_kbps: u32,
    ) -> (Option<u64>, usize, Option<GiveUp>, Vec<u32>) {
        let mut c = SizeController::new(limit, max_attempts, min_kbps);
        let mut kbps = first_kbps;
        let mut rates = vec![];
        loop {
            rates.push(kbps);
            let size = m.encode(c.attempts().len(), kbps);
            match c.record(kbps, size, Some(m.non_video), m.non_video) {
                Decision::Accept => return (Some(size), c.attempts().len(), None, rates),
                Decision::Retry { video_kbps } => kbps = video_kbps,
                Decision::GiveUp(g) => return (None, c.attempts().len(), Some(g), rates),
            }
        }
    }

    #[test]
    fn a_file_within_the_limit_is_accepted_at_once() {
        let m = Model {
            gain: 1.0,
            noise: vec![],
            floor_video: 0,
            non_video: 1_000_000,
            duration_s: 60.0,
        };
        let (size, n, g, _) = run(&m, 25_000_000, 3000, 3, 100);
        assert!(size.is_some_and(|s| s <= 25_000_000) && n == 1 && g.is_none());
    }

    #[test]
    fn the_exact_limit_is_accepted_and_one_byte_more_is_not() {
        let mut c = SizeController::new(10_000_000, 3, 100);
        assert_eq!(c.record(1000, 10_000_000, None, 0), Decision::Accept);
        let mut c = SizeController::new(10_000_000, 3, 100);
        assert!(matches!(
            c.record(1000, 10_000_001, None, 0),
            Decision::Retry { .. }
        ));
    }

    #[test]
    fn an_overshooting_encoder_is_corrected_within_three_attempts() {
        // systematic overshoot of 8..25 % with up to 3 % noise per attempt, the representative case of a hardware encoder on a busy scene
        for gain in [1.05, 1.08, 1.12, 1.18, 1.25] {
            for noise in [
                vec![0.0, 0.03, -0.03],
                vec![0.03, 0.03, 0.03],
                vec![-0.03, 0.03, 0.02],
                vec![0.03, -0.03, 0.03],
            ] {
                let m = Model {
                    gain,
                    noise,
                    floor_video: 0,
                    non_video: 1_300_000,
                    duration_s: 60.0,
                };
                let limit = 25_000_000u64;
                let first = (((limit - m.non_video) as f64 * 0.97) * 8.0 / 60.0 / 1000.0) as u32;
                let (size, n, g, rates) = run(&m, limit, first, 3, 100);
                assert!(
                    size.is_some_and(|s| s <= limit),
                    "gain {gain}: {g:?} after {n} attempts, rates {rates:?}"
                );
                assert!(n <= 3);
                assert!(
                    rates.windows(2).all(|w| w[1] < w[0]),
                    "every retry is strictly lower: {rates:?}"
                );
            }
        }
    }

    #[test]
    fn never_more_than_three_encodes_even_when_more_are_requested() {
        let m = Model {
            gain: 5.0,
            noise: vec![],
            floor_video: 0,
            non_video: 100_000,
            duration_s: 60.0,
        };
        for requested in [0u8, 1, 3, 4, 200] {
            let (size, n, _, _) = run(&m, 25_000_000, 20_000, requested, 100);
            assert!(n <= 3, "requested {requested}: {n} encodes");
            assert!(n <= usize::from(requested.max(1)));
            if let Some(s) = size {
                assert!(s <= 25_000_000);
            }
        }
    }

    #[test]
    fn an_encoder_that_ignores_a_lower_rate_ends_the_loop_early_with_its_own_reason() {
        // the measured numbers of the first run on the noisy 1080p60 scene: 1066 / 792 kbit/s requested, the picture stays at ~11.6 MB
        let mut c = SizeController::new(12_000_000, 3, 100);
        let non_video = 3_145_700;
        assert!(matches!(
            c.record(1066, 14_815_807, Some(non_video), non_video),
            Decision::Retry { .. }
        ));
        let d = c.record(792, 14_743_836, Some(non_video), non_video);
        assert!(
            matches!(d, Decision::GiveUp(GiveUp::EncoderFloor { .. })),
            "{d:?}"
        );
        assert_eq!(c.attempts().len(), 2, "the third encode is not made");
    }

    #[test]
    fn an_unreachable_limit_ends_with_a_reason_and_no_file() {
        // the encoder cannot go below 20 MB of video whatever it is asked (a floor such as an intra-only minimum quality)
        let m = Model {
            gain: 1.0,
            noise: vec![],
            floor_video: 20_000_000,
            non_video: 1_000_000,
            duration_s: 60.0,
        };
        let (size, n, g, _) = run(&m, 10_000_000, 1200, 3, 100);
        assert!(size.is_none());
        assert!(n <= 3);
        assert!(
            matches!(
                g,
                Some(
                    GiveUp::AttemptsExhausted { .. }
                        | GiveUp::BelowMinimumQuality { .. }
                        | GiveUp::EncoderFloor { .. }
                )
            ),
            "{g:?}"
        );
        assert!(
            g.unwrap()
                .explain()
                .contains("Nie opublikowano żadnego pliku")
        );
    }

    #[test]
    fn a_limit_that_would_need_less_than_the_minimum_is_refused_without_more_encodes() {
        let mut c = SizeController::new(2_000_000, 3, 500);
        // 1 s of video at 4000 kbit/s = 500 kB per second; a 100 s file is 50 MB against 2 MB: the needed rate is ~160 kbit/s < 500
        let d = c.record(4000, 50_000_000, Some(100_000), 100_000);
        assert!(
            matches!(
                d,
                Decision::GiveUp(GiveUp::BelowMinimumQuality {
                    min_video_kbps: 500,
                    ..
                })
            ),
            "{d:?}"
        );
        assert_eq!(c.attempts().len(), 1);
    }

    #[test]
    fn a_file_without_video_payload_cannot_be_corrected() {
        let mut c = SizeController::new(1_000_000, 3, 100);
        // everything in the file is non-video and still above the limit: no video bit rate can fix that
        let d = c.record(1000, 2_000_000, Some(2_000_000), 0);
        assert!(matches!(d, Decision::GiveUp(_)), "{d:?}");
    }

    #[test]
    fn an_estimate_is_used_when_the_payload_could_not_be_measured() {
        let mut c = SizeController::new(25_000_000, 3, 100);
        let d = c.record(3000, 27_000_000, None, 1_000_000);
        match d {
            Decision::Retry { video_kbps } => {
                assert!(video_kbps < 3000 && video_kbps > 2500, "{video_kbps}")
            }
            other => panic!("{other:?}"),
        }
    }
}
