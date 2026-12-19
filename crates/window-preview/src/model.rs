//! The pure model of the preview: rectangles in physical pixels of the destination window, the aspect-preserving fit and the user-visible state.

/// A rectangle in physical pixels of the destination window's client area (`right`/`bottom` exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PanelRect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// Why a preview is not shown. Each reason is shown to the user as text (stable id in the UI layer); none of them selects another window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The window does not exist any more (or the handle went stale).
    SourceClosed,
    /// The window is minimized: DWM reports a size, but the content is not known to be available (Task 042 W4).
    Minimized,
    /// The window opted out of capture (display affinity): the preview never shows or works around such content (REQ-PRV-02).
    Protected,
    /// DWM refused the registration or the update.
    NotAvailable,
    /// The panel or the source is too small to show anything.
    TooSmall,
    /// The identity of the chosen window could not be confirmed (an identity fact is unreadable or the choice is incomplete): nothing is shown.
    Unconfirmed,
}

/// What the picker shows in the preview panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewState {
    /// No window is selected, or the panel is closed.
    Idle,
    /// The thumbnail is registered and shown inside `shown`.
    Showing {
        shown: PanelRect,
    },
    Unavailable(Reason),
}

/// The panel rectangle of the UI (points, `min`/`max` corners) in physical pixels of the window: each edge is multiplied by `pixels_per_point` and rounded, so
/// two neighbouring panels share an edge exactly and the size never drifts with the scale (100 %, 125 %, 150 %, ...).
pub fn panel_from_points(min: (f32, f32), max: (f32, f32), pixels_per_point: f32) -> PanelRect {
    let px = |v: f32| (v * pixels_per_point).round() as i32;
    PanelRect {
        left: px(min.0),
        top: px(min.1),
        right: px(max.0),
        bottom: px(max.1),
    }
}

/// The largest rectangle of the source's aspect ratio that fits into `panel`, centred (integer arithmetic, error <= 1 px per side).
/// `None` when the panel or the source has no area. Never stretches: the aspect ratio of the source is kept.
pub fn fit_rect(source: (i32, i32), panel: PanelRect) -> Option<PanelRect> {
    let (sw, sh) = source;
    let (pw, ph) = (panel.width(), panel.height());
    if sw <= 0 || sh <= 0 || pw <= 0 || ph <= 0 {
        return None;
    }
    // compare sw/sh with pw/ph without division (i64: no overflow for any i32 pair)
    let (w, h) = if i64::from(sw) * i64::from(ph) >= i64::from(pw) * i64::from(sh) {
        let h = (i64::from(pw) * i64::from(sh) / i64::from(sw)) as i32;
        (pw, h.max(1))
    } else {
        let w = (i64::from(ph) * i64::from(sw) / i64::from(sh)) as i32;
        (w.max(1), ph)
    };
    let left = panel.left + (pw - w) / 2;
    let top = panel.top + (ph - h) / 2;
    Some(PanelRect {
        left,
        top,
        right: left + w,
        bottom: top + h,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(l: i32, t: i32, rt: i32, b: i32) -> PanelRect {
        PanelRect {
            left: l,
            top: t,
            right: rt,
            bottom: b,
        }
    }

    #[test]
    fn a_wide_source_fills_the_width_and_is_centred_vertically() {
        let f = fit_rect((640, 360), r(10, 10, 330, 330)).expect("fit");
        assert_eq!((f.width(), f.height()), (320, 180));
        assert_eq!((f.left, f.top), (10, 10 + (320 - 180) / 2));
    }

    #[test]
    fn a_tall_source_fills_the_height_and_is_centred_horizontally() {
        let f = fit_rect((360, 640), r(0, 0, 320, 180)).expect("fit");
        assert_eq!(f.height(), 180);
        assert!((f.width() - 101).abs() <= 1, "width {}", f.width());
        assert_eq!(f.left, (320 - f.width()) / 2);
    }

    #[test]
    fn the_aspect_ratio_is_kept_within_one_pixel_for_many_sizes() {
        for (sw, sh) in [
            (640, 360),
            (802, 489),
            (1920, 1080),
            (300, 900),
            (1, 1),
            (4000, 100),
        ] {
            for (pw, ph) in [(320, 180), (200, 200), (1000, 100), (97, 331)] {
                let panel = r(5, 7, 5 + pw, 7 + ph);
                let f = fit_rect((sw, sh), panel).expect("fit");
                assert!(
                    f.left >= panel.left
                        && f.right <= panel.right
                        && f.top >= panel.top
                        && f.bottom <= panel.bottom,
                    "inside the panel"
                );
                // |w/h - sw/sh| expressed in pixels of the smaller side
                let lhs = i64::from(f.width()) * i64::from(sh);
                let rhs = i64::from(f.height()) * i64::from(sw);
                let tol = i64::from(sw.max(sh)); // one pixel of rounding on either side
                assert!(
                    (lhs - rhs).abs() <= tol,
                    "{sw}x{sh} into {pw}x{ph}: {}x{}",
                    f.width(),
                    f.height()
                );
            }
        }
    }

    #[test]
    fn the_panel_scales_with_the_display_scale_and_keeps_its_size() {
        for (ppp, w, h) in [
            (1.0_f32, 320, 180),
            (1.25, 400, 225),
            (1.5, 480, 270),
            (2.0, 640, 360),
        ] {
            let p = panel_from_points((10.0, 20.0), (330.0, 200.0), ppp);
            assert_eq!((p.width(), p.height()), (w, h), "scale {ppp}");
        }
        // a fractional position never changes the size by more than one pixel
        let p = panel_from_points((10.3, 20.7), (330.3, 200.7), 1.25);
        assert!(
            (p.width() - 400).abs() <= 1 && (p.height() - 225).abs() <= 1,
            "{p:?}"
        );
    }

    #[test]
    fn nothing_to_show_gives_none() {
        assert_eq!(fit_rect((0, 360), r(0, 0, 10, 10)), None);
        assert_eq!(fit_rect((640, 0), r(0, 0, 10, 10)), None);
        assert_eq!(fit_rect((640, 360), r(0, 0, 0, 10)), None);
        assert_eq!(fit_rect((640, 360), r(5, 5, 4, 10)), None);
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        let f = fit_rect((i32::MAX, 1), r(0, 0, 1000, 1000)).expect("fit");
        assert_eq!(f.width(), 1000);
        assert_eq!(f.height(), 1);
    }
}
