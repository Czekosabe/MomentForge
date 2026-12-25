//! "O MomentForge" window (Task 020, E3): the full logo, the build identifier, what the program is and is not, where the source and the licence
//! information live. No network access, no automatic update check, no telemetry; nothing here claims the product is finished or declares a licence for
//! MomentForge itself (the owner has not chosen one, D-011).
//!
//! The logo is the owner's `Logo MomentForge.png` scaled to 384 x 384 by `scripts/make-branding-icons.ps1` (scaling only, proportions, colours and alpha kept) and
//! embedded as raw RGBA, so no image decoder is needed. The texture exists only while the window is open (about 0.6 MiB of GPU memory); closing the window
//! drops it, and it is uploaded ONCE per opening, never per frame.

use eframe::egui;

use crate::theme;

/// Raw RGBA (straight alpha) 384 x 384 of the full official logo, derived by `scripts/make-branding-icons.ps1`.
const LOGO_RGBA: &[u8] = include_bytes!("../../../assets/branding/derived/logo-about-384.rgba");
const LOGO_SIDE: usize = 384;

/// Repository address shown in the window (the only authorised remote of the project).
pub const REPOSITORY: &str = "https://github.com/Czekosabe/MomentForge";

/// Build identifier written by `build.rs` (`<short commit>` or `<short commit>+zmiany lokalne`, or a note when Git was unavailable).
pub const BUILD_ID: &str = env!("MF_BUILD_ID");

/// State of the About window.
#[derive(Default)]
pub struct About {
    open: bool,
    texture: Option<egui::TextureHandle>,
    copied: bool,
}

impl About {
    /// The texture this window owns (provenance gate of the evidence images).
    #[cfg(test)]
    pub(crate) fn texture_ids_for_test(&self) -> Vec<egui::TextureId> {
        self.texture.iter().map(egui::TextureHandle::id).collect()
    }

    /// Opens or closes the window.
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if !self.open {
            self.texture = None;
        }
        self.copied = false;
    }

    /// True while the window is shown.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Draws the window when it is open.
    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        if self.texture.is_none() {
            debug_assert_eq!(LOGO_RGBA.len(), LOGO_SIDE * LOGO_SIDE * 4);
            let image = egui::ColorImage::from_rgba_unmultiplied([LOGO_SIDE, LOGO_SIDE], LOGO_RGBA);
            self.texture =
                Some(ctx.load_texture("about-logo", image, egui::TextureOptions::LINEAR));
        }
        let mut open = true;
        let mut copy = false;
        // never wider than the window (the review at 800 x 460 points showed a fixed 460-point window clipped on the left)
        let width = (ctx.content_rect().width() - 48.0).clamp(240.0, 480.0);
        egui::Window::new("O MomentForge")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .constrain_to(crate::start_ui::below_nav(ctx))
            .default_width(width)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
              egui::ScrollArea::vertical().max_height((crate::start_ui::below_nav(ctx).height() - 44.0).max(120.0)).auto_shrink([false, true]).show(ui, |ui| {
                ui.set_width(width);
                let logo = (ctx.content_rect().height() - 330.0).clamp(72.0, 200.0);
                ui.vertical_centered(|ui| {
                    if let Some(t) = &self.texture {
                        ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(logo, logo)));
                    }
                    ui.label(
                        egui::RichText::new("MomentForge")
                            .size(22.0)
                            .strong()
                            .color(theme::ACCENT),
                    );
                    ui.label(
                        egui::RichText::new("wersja rozwojowa — nie jest ukończonym produktem")
                            .color(theme::TEXT_DIM),
                    );
                });
                ui.add_space(6.0);
                ui.separator();
                let block = |ui: &mut egui::Ui, title: &str, body: &str, mono: bool| {
                    ui.label(egui::RichText::new(title).small().color(theme::TEXT_DIM));
                    let text = if mono {
                        egui::RichText::new(body).monospace()
                    } else {
                        egui::RichText::new(body)
                    };
                    ui.add(egui::Label::new(text).wrap());
                    ui.add_space(4.0);
                };
                block(ui, "Build", BUILD_ID, true);
                block(
                    ui,
                    "Działanie",
                    "Lokalnie: bez konta, telemetrii, chmury i automatycznego sprawdzania aktualizacji. Oryginalne nagrania nie są zmieniane.",
                    false,
                );
                block(ui, "Repozytorium", REPOSITORY, true);
                if ui.small_button("Kopiuj adres").clicked() {
                    copy = true;
                }
                if self.copied {
                    ui.label(egui::RichText::new("Adres skopiowany do schowka.").color(theme::SUCCESS));
                }
                ui.add_space(4.0);
                block(
                    ui,
                    "Komponenty i licencje",
                    "Wykaz wykorzystanych pakietów, ich wersji i licencji: docs/DEPENDENCIES.md w repozytorium. FFmpeg jest używany jako osobne biblioteki LGPL (nie są dołączone do repozytorium).",
                    false,
                );
                block(
                    ui,
                    "Licencja projektu",
                    "jeszcze nie wybrana (decyzja właściciela)",
                    false,
                );
              });
            });
        if copy {
            ctx.copy_text(REPOSITORY.to_owned());
            self.copied = true;
        }
        if !open {
            self.open = false;
            self.texture = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{About, LOGO_RGBA, LOGO_SIDE};

    /// Task 021 (ABOUT-KEY-R): the open state follows `toggle`, so F1 (toggle) opens and closes, and Esc (toggle while open) closes.
    #[test]
    fn toggle_opens_and_closes_and_reports_the_state() {
        let mut a = About::default();
        assert!(!a.is_open());
        a.toggle();
        assert!(a.is_open());
        a.toggle();
        assert!(!a.is_open());
    }

    /// The embedded logo has the size the texture upload assumes (a wrong file would panic at the first opening of the window).
    #[test]
    fn embedded_logo_has_the_expected_size_and_is_not_blank() {
        assert_eq!(LOGO_RGBA.len(), LOGO_SIDE * LOGO_SIDE * 4);
        let (pixels, _) = LOGO_RGBA.as_chunks::<4>();
        let opaque = pixels.iter().filter(|p| p[3] > 200).count();
        assert!(opaque > 1000, "the logo must contain visible pixels");
        // the corner of the official logo is transparent (alpha kept by the scaling)
        assert_eq!(LOGO_RGBA[3], 0);
    }
}
