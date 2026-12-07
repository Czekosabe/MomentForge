//! The visual system of MomentForge (Task 019, BRANDING.md §2-§3): one warm-graphite dark theme with the orange of the official logo as the single accent.
//!
//! Rules: the accent marks what is selected, active or primary (selection, focus ring, the main action) and is never used on everything; success / warning /
//! error keep their own hues so a state never depends on the accent alone; no shadows, blur, gradients or animation (the idle cost of the UI is unchanged);
//! only egui's own styling is used (no new dependency). Values are constants so that the painters of the library grid and the editor timeline use the same
//! colours as the widgets.

use eframe::egui::{self, Color32, CornerRadius, Stroke, Theme, ThemePreference, Visuals};

/// Application background (window behind the panels) — BRANDING.md §2: warm graphite.
pub const BG_APP: Color32 = Color32::from_rgb(0x1E, 0x1B, 0x19);
/// Side panels and the top bar.
pub const BG_PANEL: Color32 = Color32::from_rgb(0x25, 0x21, 0x1F);
/// A card / tile / lane on a panel.
pub const BG_CARD: Color32 = Color32::from_rgb(0x2E, 0x29, 0x26);
/// Text fields, sliders' rails and other recessed surfaces.
pub const BG_INPUT: Color32 = Color32::from_rgb(0x17, 0x14, 0x13);
/// Widgets at rest / hovered / pressed.
pub const BG_WIDGET: Color32 = Color32::from_rgb(0x38, 0x32, 0x2E);
/// Hovered widget.
pub const BG_HOVER: Color32 = Color32::from_rgb(0x46, 0x3E, 0x39);
/// Pressed widget.
pub const BG_PRESSED: Color32 = Color32::from_rgb(0x55, 0x4A, 0x43);
/// Borders and separators.
pub const BORDER: Color32 = Color32::from_rgb(0x4A, 0x41, 0x3C);
/// Primary text (BRANDING.md §2 proposal `#EDEBE9`).
pub const TEXT: Color32 = Color32::from_rgb(0xED, 0xEB, 0xE9);
/// Secondary text (labels, hints); readable on every surface above (contrast >= 4.5:1 on `BG_PANEL`).
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xA9, 0xA2, 0x9D);
/// Disabled text.
pub const TEXT_DISABLED: Color32 = Color32::from_rgb(0x74, 0x6D, 0x68);
/// The accent of the logo (BRANDING.md §2: `#FD941F`).
pub const ACCENT: Color32 = Color32::from_rgb(0xFD, 0x94, 0x1F);
/// The accent when hovered / the slightly darker rim of an accent surface.
pub const ACCENT_DIM: Color32 = Color32::from_rgb(0xC9, 0x74, 0x18);
/// A dark orange tint for selected backgrounds (text on it stays `TEXT`).
pub const ACCENT_BG: Color32 = Color32::from_rgb(0x5A, 0x3A, 0x14);
/// Success (a finished, verified operation).
pub const SUCCESS: Color32 = Color32::from_rgb(0x7B, 0xC8, 0x7B);
/// Warning: something to read before continuing. Yellow, so it is not confused with the orange accent.
pub const WARNING: Color32 = Color32::from_rgb(0xF2, 0xE0, 0x5A);
/// Error.
pub const ERROR: Color32 = Color32::from_rgb(0xF0, 0x70, 0x5F);
/// Neutral information.
pub const INFO: Color32 = Color32::from_rgb(0x8C, 0xBE, 0xEB);
/// The playhead (it must stand out from the accent ranges).
pub const PLAYHEAD: Color32 = Color32::from_rgb(0xFF, 0x5A, 0x5A);
/// A selected range on the timeline: accent fill and the stronger accent for the selected one.
pub const RANGE_FILL: Color32 = ACCENT_DIM;
/// The selected range.
pub const RANGE_SELECTED: Color32 = ACCENT;
/// Waveform / audio lanes.
pub const WAVE: Color32 = Color32::from_rgb(0x6E, 0xBE, 0x96);

const RADIUS: u8 = 4;

fn widget(
    bg: Color32,
    weak: Color32,
    border: Color32,
    fg: Color32,
    stroke_w: f32,
) -> egui::style::WidgetVisuals {
    egui::style::WidgetVisuals {
        bg_fill: bg,
        weak_bg_fill: weak,
        bg_stroke: Stroke::new(1.0, border),
        corner_radius: CornerRadius::same(RADIUS),
        fg_stroke: Stroke::new(stroke_w, fg),
        expansion: 0.0,
    }
}

/// The dark visuals of the application.
#[must_use]
pub fn visuals() -> Visuals {
    let mut v = Visuals::dark();
    v.override_text_color = None;
    v.panel_fill = BG_PANEL;
    v.window_fill = BG_PANEL;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(RADIUS);
    v.extreme_bg_color = BG_INPUT; // text fields, slider rails
    v.faint_bg_color = BG_CARD; // striped rows
    v.code_bg_color = BG_INPUT;
    v.hyperlink_color = ACCENT;
    v.warn_fg_color = WARNING;
    v.error_fg_color = ERROR;
    v.slider_trailing_fill = true;
    v.selection.bg_fill = ACCENT_BG;
    v.selection.stroke = Stroke::new(1.5, ACCENT); // also the keyboard-focus ring
    let w = &mut v.widgets;
    w.noninteractive = widget(BG_PANEL, BG_PANEL, BORDER, TEXT_DIM, 1.0);
    w.inactive = widget(BG_WIDGET, BG_WIDGET, BORDER, TEXT, 1.0);
    w.hovered = widget(BG_HOVER, BG_HOVER, ACCENT_DIM, TEXT, 1.5);
    w.active = widget(BG_PRESSED, BG_PRESSED, ACCENT, TEXT, 2.0);
    w.open = widget(BG_HOVER, BG_HOVER, BORDER, TEXT, 1.0);
    v
}

/// Applies the theme, the spacing and the type scale to the context. Called once at start-up.
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(ThemePreference::Dark); // the documented default (REQ-NFR-06); never follows a light system theme
    ctx.set_visuals_of(Theme::Dark, visuals());
    ctx.style_mut_of(Theme::Dark, |s| {
        // the footprint of every control stays close to egui's defaults: the editor and the library lay out many controls in a row and
        // clip rather than wrap, so a larger type scale or padding would push content out of the 1360x820 default window (measured, Task 019)
        s.spacing.item_spacing = egui::vec2(8.0, 4.0);
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
        s.spacing.interact_size.y = 22.0;
        s.spacing.window_margin = egui::Margin::same(10);
        s.spacing.menu_margin = egui::Margin::same(6);
        use egui::{FontFamily, FontId, TextStyle};
        s.text_styles.insert(
            TextStyle::Heading,
            FontId::new(18.0, FontFamily::Proportional),
        );
        s.text_styles.insert(
            TextStyle::Small,
            FontId::new(11.0, FontFamily::Proportional),
        );
    });
}

/// A primary action button (the one thing the user most probably wants next): accent border and a warm tint; the text and the accessible name stay the same.
pub fn primary_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.into()).strong().color(TEXT))
        .fill(ACCENT_BG)
        .stroke(Stroke::new(1.5, ACCENT))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance of an sRGB colour.
    fn lum(c: Color32) -> f64 {
        let f = |v: u8| {
            let s = f64::from(v) / 255.0;
            if s <= 0.039_28 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }
    fn contrast(a: Color32, b: Color32) -> f64 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_and_state_colours_are_readable_on_every_surface_they_are_used_on() {
        for bg in [
            BG_APP, BG_PANEL, BG_CARD, BG_INPUT, BG_WIDGET, BG_HOVER, BG_PRESSED, ACCENT_BG,
        ] {
            assert!(
                contrast(TEXT, bg) >= 7.0,
                "primary text on {bg:?}: {}",
                contrast(TEXT, bg)
            );
        }
        for bg in [BG_APP, BG_PANEL, BG_CARD, BG_INPUT] {
            assert!(
                contrast(TEXT_DIM, bg) >= 4.5,
                "secondary text on {bg:?}: {}",
                contrast(TEXT_DIM, bg)
            );
            for fg in [ACCENT, SUCCESS, WARNING, ERROR, INFO] {
                assert!(
                    contrast(fg, bg) >= 4.5,
                    "{fg:?} on {bg:?}: {}",
                    contrast(fg, bg)
                );
            }
        }
        // the accent border of a selected / focused control is visible against the panel (non-text UI contrast >= 3:1)
        assert!(contrast(ACCENT, BG_PANEL) >= 3.0 && contrast(ACCENT, BG_CARD) >= 3.0);
    }

    #[test]
    fn accent_warning_and_error_are_distinguishable_hues() {
        // a state must never depend on the accent alone: warning (yellow) and error (red) differ clearly from the orange accent
        let dist = |a: Color32, b: Color32| {
            f64::from((i32::from(a.r()) - i32::from(b.r())).abs())
                + f64::from((i32::from(a.g()) - i32::from(b.g())).abs())
                + f64::from((i32::from(a.b()) - i32::from(b.b())).abs())
        };
        assert!(dist(ACCENT, WARNING) > 100.0);
        assert!(dist(ACCENT, ERROR) > 100.0);
        assert!(dist(WARNING, ERROR) > 100.0);
    }

    #[test]
    fn the_theme_is_dark_and_selection_uses_the_accent_not_the_default_blue() {
        let v = visuals();
        assert!(v.dark_mode);
        assert_eq!(v.selection.stroke.color, ACCENT);
        assert_eq!(v.selection.bg_fill, ACCENT_BG);
        assert_eq!(v.hyperlink_color, ACCENT);
        // the accent brand colour is the logo's (BRANDING.md §2)
        assert_eq!((ACCENT.r(), ACCENT.g(), ACCENT.b()), (0xFD, 0x94, 0x1F));
    }
}
