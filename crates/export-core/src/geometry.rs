//! Output size and frame rate.
//!
//! Rules (Task 015 §15): never enlarge the picture or raise the frame rate beyond the source; keep the aspect ratio (no stretching); dimensions are
//! even (4:2:0 chroma) and within the encoder's limits; a constant frame rate is introduced ONLY when the person asked for a rate lower than the
//! source has, and the plan says so.

use crate::caps::{EncoderCap, SourceVideo};
use crate::request::{FpsChoice, ResolutionChoice};

/// Frame-rate decision, as it will be executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpsPlan {
    /// Every source frame keeps its own time stamp (no conversion).
    Passthrough,
    /// Constant frame rate `num/den` (frames are dropped to reach it).
    Constant {
        /// Numerator.
        num: u32,
        /// Denominator.
        den: u32,
    },
}

/// Why a size could not be computed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeometryError {
    /// The source picture is empty or odd-sized in a way that cannot be written without cropping or stretching.
    Source(String),
    /// The result is outside what the encoder accepts.
    EncoderLimits(String),
}

impl std::fmt::Display for GeometryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GeometryError::Source(s) | GeometryError::EncoderLimits(s) => f.write_str(s),
        }
    }
}

/// The output picture and rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// True when the picture is scaled (otherwise it is written at its source size).
    pub scaled: bool,
    /// Frame rate decision.
    pub fps: FpsPlan,
    /// True when the requested height or rate was higher than the source and was therefore NOT applied (shown to the person).
    pub kept_source_because_not_enlarging: bool,
}

/// Computes the output picture and rate.
pub fn compute(
    v: &SourceVideo,
    res: ResolutionChoice,
    fps: FpsChoice,
    enc: &EncoderCap,
) -> Result<Geometry, GeometryError> {
    if v.width == 0 || v.height == 0 {
        return Err(GeometryError::Source(
            "the source picture has no size".into(),
        ));
    }
    if !v.width.is_multiple_of(2) || !v.height.is_multiple_of(2) {
        return Err(GeometryError::Source(format!(
            "source size {}x{} is odd: 4:2:0 output needs even dimensions and the picture is neither cropped nor stretched",
            v.width, v.height
        )));
    }
    let mut kept = false;
    let (w, h, scaled) = match res {
        ResolutionChoice::Source => (v.width, v.height, false),
        ResolutionChoice::MaxHeight(target) => {
            if target >= v.height {
                if target > v.height {
                    kept = true;
                }
                (v.width, v.height, false)
            } else {
                // height: the requested one made even (rounded DOWN, never above the request); width = source width * h / source height to the
                // nearest even number, computed exactly in integers (round(a/b) = (2a + b) / 2b with b = 2 * source height)
                let h = (u64::from(target) & !1).max(2);
                let b = u64::from(v.height) * 2;
                let w = 2 * ((2 * u64::from(v.width) * h + b) / (2 * b));
                let w = w.max(2);
                (
                    u32::try_from(w).map_err(|_| GeometryError::Source("width overflow".into()))?,
                    u32::try_from(h)
                        .map_err(|_| GeometryError::Source("height overflow".into()))?,
                    true,
                )
            }
        }
    };
    if w < enc.min_size.0 || h < enc.min_size.1 {
        return Err(GeometryError::EncoderLimits(format!(
            "{w}x{h} is smaller than the {} accepts ({}x{} at least)",
            enc.id.ffmpeg_name(),
            enc.min_size.0,
            enc.min_size.1
        )));
    }
    if w > enc.max_size_px.0 || h > enc.max_size_px.1 {
        return Err(GeometryError::EncoderLimits(format!(
            "{w}x{h} is larger than the {} accepts ({}x{} at most); choose a smaller resolution",
            enc.id.ffmpeg_name(),
            enc.max_size_px.0,
            enc.max_size_px.1
        )));
    }

    let (sn, sd) = (v.fps.0.max(1), v.fps.1.max(1));
    let fps_plan = match fps {
        FpsChoice::Source => FpsPlan::Passthrough,
        FpsChoice::AtMost(cap) => {
            let cap = cap.max(1);
            // the highest rate the source reaches (the peak for a variable-rate source, the nominal rate otherwise), in thousandths of fps
            let source_milli = if v.variable_rate {
                u64::from(v.peak_fps_milli.unwrap_or(0)).max(u64::from(sn) * 1000 / u64::from(sd))
            } else {
                u64::from(sn) * 1000 / u64::from(sd)
            };
            if source_milli <= u64::from(cap) * 1000 + 1 {
                if source_milli * 100 < u64::from(cap) * 1000 * 98 {
                    kept = true; // asked for clearly more than the source has (more than 2 % away, so 59.94 vs 60 is not reported): not raised
                }
                FpsPlan::Passthrough
            } else if !v.variable_rate
                && sd == 1001
                && is_exact_multiple(u64::from(sn), 1001, u64::from(cap) * 1000, 1001)
            {
                // NTSC family (59.94 -> 29.97): keep the exact half instead of a slightly different rate
                FpsPlan::Constant {
                    num: cap * 1000,
                    den: 1001,
                }
            } else {
                FpsPlan::Constant { num: cap, den: 1 }
            }
        }
    };
    Ok(Geometry {
        width: w,
        height: h,
        scaled,
        fps: fps_plan,
        kept_source_because_not_enlarging: kept,
    })
}

/// True when `a_num/a_den` is an exact integer multiple (>= 2) of `b_num/b_den`.
fn is_exact_multiple(a_num: u64, a_den: u64, b_num: u64, b_den: u64) -> bool {
    let lhs = u128::from(a_num) * u128::from(b_den);
    let rhs = u128::from(b_num) * u128::from(a_den);
    rhs != 0 && lhs % rhs == 0 && lhs / rhs >= 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caps::{Capabilities, EncoderId};

    fn enc() -> EncoderCap {
        Capabilities::builtin()
            .encoders
            .into_iter()
            .find(|e| e.id == EncoderId::H264Nvenc)
            .unwrap()
    }

    fn vid(w: u32, h: u32, fps: (u32, u32)) -> SourceVideo {
        SourceVideo {
            codec: "h264".into(),
            width: w,
            height: h,
            bit_depth: 8,
            hdr: false,
            chroma_420: true,
            fps,
            variable_rate: false,
            peak_fps_milli: None,
        }
    }

    #[test]
    fn source_size_is_kept_exactly() {
        let g = compute(
            &vid(1920, 1080, (60, 1)),
            ResolutionChoice::Source,
            FpsChoice::Source,
            &enc(),
        )
        .unwrap();
        assert_eq!(
            (g.width, g.height, g.scaled, g.fps),
            (1920, 1080, false, FpsPlan::Passthrough)
        );
    }

    #[test]
    fn downscale_keeps_the_aspect_ratio_with_even_dimensions() {
        let cases = [
            ((1920, 1080), 720),
            ((1920, 1080), 480),
            ((2560, 1440), 1080),
            ((3440, 1440), 1080),
            ((1920, 1200), 720),
            ((1080, 1920), 720), // portrait
        ];
        for ((sw, sh), target) in cases {
            let g = compute(
                &vid(sw, sh, (30, 1)),
                ResolutionChoice::MaxHeight(target),
                FpsChoice::Source,
                &enc(),
            )
            .unwrap();
            assert!(g.scaled);
            assert_eq!(g.height, target);
            assert_eq!(g.width % 2, 0);
            assert_eq!(g.height % 2, 0);
            // the aspect error is below one pixel of width (no stretching)
            let exact = f64::from(sw) * f64::from(target) / f64::from(sh);
            assert!(
                (f64::from(g.width) - exact).abs() <= 1.0,
                "{sw}x{sh}->{target}: {}x{} vs {exact}",
                g.width,
                g.height
            );
        }
        let g = compute(
            &vid(1920, 1080, (30, 1)),
            ResolutionChoice::MaxHeight(720),
            FpsChoice::Source,
            &enc(),
        )
        .unwrap();
        assert_eq!((g.width, g.height), (1280, 720));
        let g = compute(
            &vid(1920, 1080, (30, 1)),
            ResolutionChoice::MaxHeight(480),
            FpsChoice::Source,
            &enc(),
        );
        assert!(matches!(g, Err(GeometryError::EncoderLimits(_)) | Ok(_)));
        assert_eq!(g.map(|g| (g.width, g.height)).unwrap_or((0, 0)), (854, 480));
        let g = compute(
            &vid(3440, 1440, (30, 1)),
            ResolutionChoice::MaxHeight(1080),
            FpsChoice::Source,
            &enc(),
        )
        .unwrap();
        assert_eq!((g.width, g.height), (2580, 1080));
        let g = compute(
            &vid(1920, 1080, (30, 1)),
            ResolutionChoice::MaxHeight(721),
            FpsChoice::Source,
            &enc(),
        )
        .unwrap();
        assert_eq!(
            g.height, 720,
            "an odd request is rounded DOWN, never above it"
        );
    }

    #[test]
    fn never_enlarges() {
        let g = compute(
            &vid(1280, 720, (30, 1)),
            ResolutionChoice::MaxHeight(1080),
            FpsChoice::Source,
            &enc(),
        )
        .unwrap();
        assert_eq!((g.width, g.height, g.scaled), (1280, 720, false));
        assert!(g.kept_source_because_not_enlarging);
    }

    #[test]
    fn odd_source_is_refused_not_cropped() {
        assert!(matches!(
            compute(
                &vid(1921, 1080, (30, 1)),
                ResolutionChoice::Source,
                FpsChoice::Source,
                &enc()
            ),
            Err(GeometryError::Source(_))
        ));
    }

    #[test]
    fn encoder_limits_are_enforced_before_any_encoding() {
        assert!(matches!(
            compute(
                &vid(7680, 4320, (30, 1)),
                ResolutionChoice::Source,
                FpsChoice::Source,
                &enc()
            ),
            Err(GeometryError::EncoderLimits(_))
        ));
        assert!(matches!(
            compute(
                &vid(1920, 1080, (30, 1)),
                ResolutionChoice::MaxHeight(90),
                FpsChoice::Source,
                &enc()
            ),
            Err(GeometryError::EncoderLimits(_))
        ));
    }

    #[test]
    fn frame_rate_is_never_raised_and_cfr_is_explicit() {
        let g60 = compute(
            &vid(1920, 1080, (60, 1)),
            ResolutionChoice::Source,
            FpsChoice::AtMost(30),
            &enc(),
        )
        .unwrap();
        assert_eq!(g60.fps, FpsPlan::Constant { num: 30, den: 1 });
        let g30 = compute(
            &vid(1920, 1080, (30, 1)),
            ResolutionChoice::Source,
            FpsChoice::AtMost(60),
            &enc(),
        )
        .unwrap();
        assert_eq!(g30.fps, FpsPlan::Passthrough);
        assert!(g30.kept_source_because_not_enlarging);
        let same = compute(
            &vid(1920, 1080, (60, 1)),
            ResolutionChoice::Source,
            FpsChoice::AtMost(60),
            &enc(),
        )
        .unwrap();
        assert_eq!(same.fps, FpsPlan::Passthrough);
        assert!(!same.kept_source_because_not_enlarging);
    }

    #[test]
    fn ntsc_family_keeps_the_exact_half() {
        let g = compute(
            &vid(1920, 1080, (60000, 1001)),
            ResolutionChoice::Source,
            FpsChoice::AtMost(30),
            &enc(),
        )
        .unwrap();
        assert_eq!(
            g.fps,
            FpsPlan::Constant {
                num: 30000,
                den: 1001
            }
        );
        // 59.94 asked for 60 -> unchanged
        let u = compute(
            &vid(1920, 1080, (60000, 1001)),
            ResolutionChoice::Source,
            FpsChoice::AtMost(60),
            &enc(),
        )
        .unwrap();
        assert_eq!(u.fps, FpsPlan::Passthrough);
    }

    #[test]
    fn non_integer_ratio_uses_the_requested_rate_exactly() {
        let g = compute(
            &vid(1920, 1080, (144, 1)),
            ResolutionChoice::Source,
            FpsChoice::AtMost(60),
            &enc(),
        )
        .unwrap();
        assert_eq!(g.fps, FpsPlan::Constant { num: 60, den: 1 });
    }

    #[test]
    fn variable_rate_source_stays_variable_unless_a_lower_peak_is_asked() {
        let mut v = vid(1920, 1080, (30, 1));
        v.variable_rate = true;
        v.peak_fps_milli = Some(30_000);
        let same = compute(&v, ResolutionChoice::Source, FpsChoice::Source, &enc()).unwrap();
        assert_eq!(
            same.fps,
            FpsPlan::Passthrough,
            "no CFR without an explicit decision"
        );
        let cap60 = compute(&v, ResolutionChoice::Source, FpsChoice::AtMost(60), &enc()).unwrap();
        assert_eq!(cap60.fps, FpsPlan::Passthrough);
        v.peak_fps_milli = Some(60_000);
        let cap30 = compute(&v, ResolutionChoice::Source, FpsChoice::AtMost(30), &enc()).unwrap();
        assert_eq!(cap30.fps, FpsPlan::Constant { num: 30, den: 1 });
    }
}
