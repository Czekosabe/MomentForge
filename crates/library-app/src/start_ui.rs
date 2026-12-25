//! The first screen of the application (Task 055): the navigation bar (brand, Start / Library / Recording, settings) and the Start screen (the Instant Replay
//! hero with its dial, the three latest clips).
//!
//! * Everything is plain egui, painted from data the application hands over ([`StartInput`]); the module owns no controller and starts nothing. Every click is
//!   returned as a [`StartAct`] and goes through the same commands as the buttons of the Instant Replay window and the hotkeys.
//! * The state shown is the state of the backend ([`ReplayStatus`]): in this build (Instant Replay is not released) it says so and offers to open the Library
//!   instead of showing an active buffer or a shortcut that does nothing.
//! * Cost: no animation except a 150 ms fade/slide when the screen changes (none when the style's animation time is zero); the decoration (the wave) is
//!   computed once per size; the clock is redrawn only when its text changes (the caller repaints once a second while a buffer exists).

#![forbid(unsafe_code)]

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke,
    StrokeKind, Vec2,
};
use localization::{Msg, t};

use crate::replay_model::{ReplayState, ReplayStatus, SaveResult, Tone, Unavailable};
use crate::replay_ui::{last_save_text, length_msg};
use crate::theme;

/// The three screens of the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Screen {
    #[default]
    Start,
    Library,
    Recording,
}

impl Screen {
    pub fn parse(s: &str) -> Option<Screen> {
        match s {
            "start" => Some(Screen::Start),
            "library" => Some(Screen::Library),
            "recording" => Some(Screen::Recording),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Screen::Start => "start",
            Screen::Library => "library",
            Screen::Recording => "recording",
        }
    }
}

// --- the palette of the new look (also in `theme`; the Start screen paints its own surfaces) -------------------------------------------------------
pub const SURFACE: Color32 = Color32::from_rgb(0x1A, 0x1B, 0x21);
pub const LINE: Color32 = Color32::from_rgb(0x2C, 0x2D, 0x33);
pub const MINT: Color32 = Color32::from_rgb(0x77, 0xE9, 0xBE);
pub const AMBER: Color32 = Color32::from_rgb(0xFF, 0xA3, 0x32);
const ON_AMBER: Color32 = Color32::from_rgb(0x1A, 0x1B, 0x21);

/// Heights and margins of the layout (points). At the reference window 1360 x 820 the bar is 76 and the hero about 336 high.
pub fn nav_height(win_h: f32) -> f32 {
    (win_h * 0.0927).clamp(50.0, 76.0)
}

/// The room of floating windows: under the navigation bar, which holds the Stop of a running recording and must not be covered.
pub fn below_nav(ctx: &egui::Context) -> egui::Rect {
    let mut area = ctx.content_rect();
    area.min.y += nav_height(area.height());
    area
}

pub fn hero_height(win_h: f32) -> f32 {
    (win_h * 0.41).clamp(296.0, 340.0)
}

pub fn page_margin(win_w: f32) -> f32 {
    margin(win_w)
}

fn margin(win_w: f32) -> f32 {
    (win_w * 0.04).clamp(20.0, 56.0)
}

/// What the user did on the bar this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavAct {
    Language,
    Hotkeys,
    ReplayDetails,
    About,
    /// The Stop of a recording that runs (Task 056): the way to stop it does not depend on the screen shown.
    StopRecording,
}

/// What runs in the background and must stay visible and controllable from every screen (Task 056).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NavStatus {
    /// A recording that is starting, running or ending: the text of its state, and whether Stop is still possible.
    pub recording: Option<(String, bool)>,
    /// The editor is open on the Library (its save and its queue go on while another screen is shown): the text of the chip; a click returns to it.
    pub editing: Option<String>,
}

/// A small downward chevron drawn as two lines (the system font has no glyph for it).
fn chevron(painter: &egui::Painter, c: Pos2, half: f32, colour: Color32) {
    let s = Stroke::new(1.6, colour);
    painter.line_segment(
        [
            Pos2::new(c.x - half, c.y - half * 0.5),
            Pos2::new(c.x, c.y + half * 0.5),
        ],
        s,
    );
    painter.line_segment(
        [
            Pos2::new(c.x, c.y + half * 0.5),
            Pos2::new(c.x + half, c.y - half * 0.5),
        ],
        s,
    );
}

/// Three dots (the "more" menu).
fn dots(painter: &egui::Painter, c: Pos2, colour: Color32) {
    for dx in [-6.0, 0.0, 6.0] {
        painter.circle_filled(Pos2::new(c.x + dx, c.y), 1.8, colour);
    }
}

/// A flat text button with a chevron after the text (a menu or a details opener).
fn text_chevron(
    ui: &mut egui::Ui,
    text: &str,
    size: f32,
    colour: Color32,
    min_h: f32,
) -> egui::Response {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(size), colour);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(g.size().x + 26.0, min_h), Sense::click());
    let col = if resp.hovered() || resp.has_focus() {
        theme::TEXT
    } else {
        colour
    };
    let p = ui.painter();
    let g = p.layout_no_wrap(text.to_string(), FontId::proportional(size), col);
    p.galley(
        Pos2::new(rect.min.x, rect.center().y - g.size().y / 2.0),
        g.clone(),
        col,
    );
    chevron(
        p,
        Pos2::new(rect.min.x + g.size().x + 14.0, rect.center().y),
        4.0,
        col,
    );
    if resp.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            6.0,
            Stroke::new(1.5, theme::TEXT),
            StrokeKind::Outside,
        );
    }
    resp
}

fn a11y(ui: &egui::Ui, r: &egui::Response, id: &str) {
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_author_id(id.to_string()));
}

/// The bar: the brand on the left, the three screens in the middle, the settings menu on the right. `brand`: the icon texture (the owner's official icon).
pub fn nav_bar(
    ui: &mut egui::Ui,
    screen: &mut Screen,
    brand: Option<&egui::TextureHandle>,
    status: &NavStatus,
) -> Option<NavAct> {
    let full = ui.max_rect();
    let h = full.height();
    let m = margin(full.width());
    let painter = ui.painter().clone();
    painter.line_segment(
        [
            Pos2::new(full.min.x, full.max.y - 0.5),
            Pos2::new(full.max.x, full.max.y - 0.5),
        ],
        Stroke::new(1.0, LINE),
    );
    // brand
    let icon = (h * 0.52).clamp(26.0, 40.0);
    let icon_rect = Rect::from_min_size(
        Pos2::new(full.min.x + m, full.center().y - icon / 2.0),
        Vec2::splat(icon),
    );
    if let Some(tex) = brand {
        painter.image(
            tex.id(),
            icon_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    let name_font = FontId::proportional((h * 0.34).clamp(18.0, 26.0));
    let moment = painter.layout_no_wrap("Moment".into(), name_font.clone(), theme::TEXT);
    let forge = painter.layout_no_wrap("Forge".into(), name_font, AMBER);
    let nx = icon_rect.max.x + 10.0;
    let ny = full.center().y - moment.size().y / 2.0;
    let name_w = moment.size().x + forge.size().x;
    painter.galley(Pos2::new(nx, ny), moment.clone(), theme::TEXT);
    painter.galley(Pos2::new(nx + moment.size().x, ny), forge, AMBER);
    let brand_right = nx + name_w;
    // the three screens, centred in the free space between the brand and the settings (never under them)
    let tabs = [
        (Screen::Start, "nav.tab.start", "mf.nav.start"),
        (Screen::Library, "nav.tab.library", "mf.nav.library"),
        (Screen::Recording, "nav.tab.recording", "mf.nav.recording"),
    ];
    let font = FontId::proportional(15.0);
    let gap = 34.0;
    let galleys: Vec<_> = tabs
        .iter()
        .map(|(_, k, _)| painter.layout_no_wrap(t(k), font.clone(), theme::TEXT_DIM))
        .collect();
    let total: f32 =
        galleys.iter().map(|g| g.size().x).sum::<f32>() + gap * (tabs.len() as f32 - 1.0);
    let settings_w = 120.0;
    // the status chips (a running recording, an open edit) sit between the screens and the settings and take their room from the tabs, never the other way
    let small = FontId::proportional(13.5);
    let rec_label = status.recording.as_ref().map(|(l, _)| {
        painter
            .layout_no_wrap(l.clone(), small.clone(), theme::TEXT)
            .size()
            .x
            + 22.0
    });
    let stop_w = painter
        .layout_no_wrap(t("nav.rec.stop"), small.clone(), theme::TEXT)
        .size()
        .x
        + 22.0;
    let edit_label = status.editing.as_ref().map(|l| {
        painter
            .layout_no_wrap(l.clone(), small.clone(), theme::TEXT)
            .size()
            .x
            + 22.0
    });
    let mut chips_w = 0.0;
    if let Some(w) = rec_label {
        chips_w +=
            w + if status.recording.as_ref().is_some_and(|r| r.1) {
                stop_w + 6.0
            } else {
                0.0
            } + 10.0;
    }
    if let Some(w) = edit_label {
        chips_w += w + 10.0;
    }
    let free_l = brand_right + 24.0;
    let free_r = full.max.x - m - settings_w - chips_w;
    let mut x = (full.center().x - total / 2.0).clamp(free_l, (free_r - total).max(free_l));
    for ((s, _, id), g) in tabs.iter().zip(galleys) {
        let r = Rect::from_min_size(
            Pos2::new(x - 6.0, full.min.y + h * 0.18),
            Vec2::new(g.size().x + 12.0, h * 0.82),
        );
        let resp = ui.interact(
            r,
            ui.make_persistent_id(("mf.nav-tab", *id)),
            Sense::click(),
        );
        a11y(ui, &resp, id);
        resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::Tab,
                true,
                *screen == *s,
                t(match s {
                    Screen::Start => "nav.tab.start",
                    Screen::Library => "nav.tab.library",
                    Screen::Recording => "nav.tab.recording",
                }),
            )
        });
        let active = *screen == *s;
        let colour = if active {
            AMBER
        } else if resp.hovered() || resp.has_focus() {
            theme::TEXT
        } else {
            theme::TEXT_DIM
        };
        let gal = painter.layout_no_wrap(g.text().to_string(), font.clone(), colour);
        painter.galley(
            Pos2::new(x, full.center().y - gal.size().y / 2.0),
            gal,
            colour,
        );
        if active {
            painter.line_segment(
                [
                    Pos2::new(x - 6.0, full.max.y - 1.5),
                    Pos2::new(x + g.size().x + 6.0, full.max.y - 1.5),
                ],
                Stroke::new(2.0, AMBER),
            );
        }
        if resp.has_focus() {
            painter.rect_stroke(
                r.shrink(2.0),
                6.0,
                Stroke::new(1.5, theme::TEXT),
                StrokeKind::Inside,
            );
        }
        if resp.clicked() {
            *screen = *s;
        }
        x += g.size().x + gap;
    }
    // settings: a menu with everything that is not a screen of its own
    let mut act = None;
    let set_rect = Rect::from_min_size(
        Pos2::new(full.max.x - m - settings_w, full.center().y - 17.0),
        Vec2::new(settings_w, 34.0),
    );
    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(set_rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    let resp = text_chevron(&mut inner, &t("nav.settings"), 14.5, theme::TEXT_DIM, 34.0);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("nav.settings")));
    egui::Popup::menu(&resp)
        .id(ui.make_persistent_id("mf.nav.settings-popup"))
        .show(|ui| {
            ui.set_min_width(190.0);
            for (label, a, id) in [
                ("nav.language", NavAct::Language, "mf.nav.language"),
                ("nav.hotkeys", NavAct::Hotkeys, "mf.nav.hotkeys"),
                ("nav.replay", NavAct::ReplayDetails, "mf.nav.replay"),
                ("nav.about", NavAct::About, "mf.nav.about"),
            ] {
                let b = ui.button(t(label));
                a11y(ui, &b, id);
                if b.clicked() {
                    act = Some(a);
                    ui.close();
                }
            }
        });
    a11y(&inner, &resp, "mf.nav.settings");
    // the chips: right to left, ending where the settings begin
    if chips_w > 0.0 {
        let chips_rect = Rect::from_min_max(
            Pos2::new(set_rect.min.x - 8.0 - chips_w, full.center().y - 15.0),
            Pos2::new(set_rect.min.x - 8.0, full.center().y + 15.0),
        );
        let mut chips = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(chips_rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        chips.spacing_mut().item_spacing.x = 6.0;
        if let Some(text) = &status.editing {
            let b = chips.add(egui::Button::new(RichText::new(text).size(13.5)));
            a11y(&chips, &b, "mf.nav.editing");
            if b.clicked() {
                *screen = Screen::Library;
            }
            chips.add_space(4.0);
        }
        if let Some((text, can_stop)) = &status.recording {
            if *can_stop {
                let b = chips.add(egui::Button::new(
                    RichText::new(t("nav.rec.stop")).size(13.5),
                ));
                a11y(&chips, &b, "mf.nav.rec-stop");
                if b.clicked() {
                    act = Some(NavAct::StopRecording);
                }
            }
            // the state as text first (colour is only an addition), a click on it opens the Recording screen
            let b = chips.add(
                egui::Button::new(
                    RichText::new(format!("\u{25CF} {text}"))
                        .size(13.5)
                        .color(theme::ERROR),
                )
                .frame(false),
            );
            a11y(&chips, &b, "mf.nav.rec-status");
            if b.clicked() {
                *screen = Screen::Recording;
            }
        }
    }
    act
}

// ------------------------------------------------------------------------------------------------------------------------------------------------
// The hero
// ------------------------------------------------------------------------------------------------------------------------------------------------

/// What the main action of the hero is in a given state (pure: tested without a window).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primary {
    /// The feature is locked in this build: the useful substitute opens the Library.
    OpenLibrary,
    /// Instant Replay is off and a source is chosen: switch it on (a conscious action; nothing starts by itself).
    TurnOn,
    /// Instant Replay is off and no source is chosen.
    ChooseWindow,
    /// Save the last X (history exists or is being collected).
    Save,
    /// A save or the switch-off is running: shown, not clickable.
    Busy(BusyKind),
    /// Capture stopped (source lost, disk full, fault): the details say why.
    Details,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusyKind {
    Saving,
    Stopping,
    Preparing,
}

pub fn primary_for(st: &ReplayStatus, has_source: bool) -> Primary {
    if st.unavailable == Some(Unavailable::NotReleased) {
        return Primary::OpenLibrary;
    }
    match st.state {
        ReplayState::Disabled => {
            if has_source {
                Primary::TurnOn
            } else {
                Primary::ChooseWindow
            }
        }
        ReplayState::Preparing => Primary::Busy(BusyKind::Preparing),
        ReplayState::Buffering | ReplayState::HistoryAvailable => Primary::Save,
        ReplayState::SavingClip => Primary::Busy(BusyKind::Saving),
        ReplayState::Stopping => Primary::Busy(BusyKind::Stopping),
        ReplayState::SourceLost | ReplayState::StorageFull | ReplayState::Error => Primary::Details,
    }
}

/// `MM:SS` with constant-width digits (the dial shows the history that REALLY exists).
pub fn dial_text(available_ms: u64) -> String {
    let s = available_ms / 1000;
    if s >= 6000 {
        format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// Fraction of the selected history that exists (the arc of the dial).
pub fn dial_fraction(available_ms: u64, configured_ms: u64) -> f32 {
    if configured_ms == 0 {
        0.0
    } else {
        (available_ms as f64 / configured_ms as f64).clamp(0.0, 1.0) as f32
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StartAct {
    OpenLibrary,
    OpenDetails,
    TurnOn,
    TurnOff,
    Save,
    SetHistory(u32),
    /// Task 056: the length of the clip that "Save the last X" writes (the second field of the dial menu).
    SetSave(u32),
    OpenClip(i64),
    RevealClip(i64),
    ShowAll,
}

/// One of the latest clips.
pub struct RecentCard<'a> {
    pub id: i64,
    pub title: String,
    pub subtitle: String,
    pub duration: String,
    pub texture: Option<&'a egui::TextureHandle>,
}

/// Everything the screen needs (read only).
pub struct StartInput<'a> {
    pub status: &'a ReplayStatus,
    pub save_s: u32,
    pub history_s: u32,
    /// Choices of the history length for the dial menu (seconds).
    pub history_choices: &'a [u32],
    /// Choices of the length of the saved clip for the dial menu (seconds; never longer than the history).
    pub save_choices: &'a [u32],
    /// The window chosen as the source, if any.
    pub window_label: Option<String>,
    /// The shortcut of "Save the last X" when it is really registered now.
    pub shortcut: Option<String>,
    pub recent: &'a [RecentCard<'a>],
    pub library_empty: bool,
}

/// The decoration of the hero is computed once for a size.
#[derive(Default)]
pub struct StartCache {
    key: Option<(i32, i32, i32, i32)>,
    wave: Vec<Shape>,
    /// Number of times the decoration was computed (the tests check that a repaint at the same size does not compute it again).
    pub wave_builds: u32,
}

/// The curves of the wave in absolute coordinates inside `hero`: a bundle of thin amber lines that spreads from the dial to the left and leaves through
/// the right edge. Pure function of the rectangle.
pub fn wave_lines(hero: Rect, dial_center: Pos2, dial_r: f32) -> Vec<Vec<Pos2>> {
    let mut out = Vec::new();
    let x0 = hero.min.x + hero.width() * 0.58;
    let x1 = hero.max.x - 2.0;
    let n = 18;
    for k in 0..n {
        let f = k as f32 / (n as f32 - 1.0); // 0 .. 1 across the bundle
        let phase = f * 2.4;
        let amp = hero.height() * (0.07 + 0.20 * f);
        let mut pts = Vec::with_capacity(72);
        for i in 0..72 {
            let u = i as f32 / 71.0; // 0 at the left end, 1 at the right edge
            let x = x0 + (x1 - x0) * u;
            // the bundle is thin on the left, wide in the middle, and converges at the right edge
            let env = (u * std::f32::consts::PI).sin().max(0.0).powf(0.8);
            let y = dial_center.y
                + (u * 6.0 - phase).sin() * amp * env
                + (f - 0.5) * hero.height() * 0.16 * (1.0 - u * 0.6);
            let y = y.clamp(
                hero.min.y + hero.height() * 0.12,
                hero.max.y - hero.height() * 0.12,
            );
            // nothing is drawn over the dial itself
            let dx = x - dial_center.x;
            let dy = y - dial_center.y;
            if dial_r > 0.0 && (dx * dx + dy * dy).sqrt() < dial_r * 1.04 {
                continue;
            }
            pts.push(Pos2::new(x, y));
        }
        if pts.len() > 3 {
            out.push(pts);
        }
    }
    out
}

fn tone_colour(tone: Tone) -> Color32 {
    match tone {
        Tone::Ok => MINT,
        Tone::Neutral => theme::TEXT_DIM,
        Tone::Problem => theme::WARNING,
    }
}

fn status_label(st: &ReplayStatus) -> (String, Color32) {
    if st.unavailable == Some(Unavailable::NotReleased) {
        return (t("start.status.locked"), theme::TEXT_DIM);
    }
    (st.state.msg().render(), tone_colour(st.state.tone()))
}

/// The whole Start screen. Returns the actions of this frame.
pub fn start_screen(
    ui: &mut egui::Ui,
    cache: &mut StartCache,
    inp: &StartInput<'_>,
) -> Vec<StartAct> {
    let mut acts = Vec::new();
    let win = ui.ctx().content_rect();
    let m = margin(win.width());
    let cw = (ui.available_width() - 2.0 * m).max(280.0);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.add_space(m);
                ui.vertical(|ui| {
                    ui.set_width(cw);
                    hero(ui, cache, inp, cw, hero_height(win.height()), &mut acts);
                    ui.add_space(22.0);
                    recent_section(
                        ui,
                        inp,
                        cw,
                        win.height()
                            - nav_height(win.height())
                            - 16.0
                            - hero_height(win.height())
                            - 22.0
                            - 46.0
                            - 24.0,
                        &mut acts,
                    );
                    ui.add_space(24.0);
                });
            });
        });
    acts
}

fn hero(
    ui: &mut egui::Ui,
    cache: &mut StartCache,
    inp: &StartInput<'_>,
    cw: f32,
    h: f32,
    acts: &mut Vec<StartAct>,
) {
    let st = inp.status;
    let narrow = cw < 760.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(cw, h), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 20.0, SURFACE);
    painter.rect_stroke(rect, 20.0, Stroke::new(1.0, LINE), StrokeKind::Inside);
    // the dial
    // 056C: a smaller dial instead of none on a narrow page (a 150 % scale leaves ~600 points): the history and save length stay reachable
    let dial_r = if cw < 520.0 {
        0.0
    } else if cw < 620.0 {
        60.0
    } else if narrow {
        72.0
    } else {
        (h * 0.43).min(150.0)
    };
    let dial_c = Pos2::new(
        rect.max.x - (dial_r + 40.0).max(0.0) - cw * 0.03,
        rect.center().y,
    );
    // the wave behind (static; computed once per size)
    let key = (
        rect.min.x as i32,
        rect.min.y as i32,
        rect.width() as i32,
        rect.height() as i32,
    );
    if cache.key != Some(key) {
        cache.wave = wave_lines(rect, dial_c, dial_r)
            .into_iter()
            .enumerate()
            .map(|(i, pts)| {
                let a = 14 + (i as u32 * 3) % 42;
                Shape::line(
                    pts,
                    Stroke::new(
                        1.0,
                        Color32::from_rgba_unmultiplied(0xFF, 0xA3, 0x32, a as u8),
                    ),
                )
            })
            .collect();
        cache.key = Some(key);
        cache.wave_builds += 1;
    }
    if !narrow {
        painter.extend(cache.wave.clone());
    }
    // --- left column -------------------------------------------------------------------------------------------------------------------------
    let pad = (cw * 0.045).clamp(20.0, 52.0);
    let text_w = (if dial_r > 0.0 {
        dial_c.x - dial_r - 30.0 - rect.min.x
    } else {
        cw
    } - pad)
        .max(240.0);
    let col = Rect::from_min_size(
        Pos2::new(rect.min.x + pad, rect.min.y + pad * 0.9),
        Vec2::new(text_w, h - pad * 1.5),
    );
    let mut col_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(col)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let (label, colour) = status_label(st);
    col_ui.horizontal(|ui| {
        let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 4.5, colour);
        let r = ui.label(
            RichText::new(label.to_uppercase())
                .size(12.0)
                .strong()
                .color(colour),
        );
        a11y(ui, &r, "mf.start.status");
    });
    col_ui.add_space(6.0);
    let title_size = (cw * 0.04).clamp(34.0, 56.0);
    let r = col_ui.label(
        RichText::new(t("start.title"))
            .size(title_size)
            .strong()
            .color(theme::TEXT),
    );
    a11y(&col_ui, &r, "mf.start.title");
    if let Some(u) = st
        .unavailable
        .filter(|u| *u == Unavailable::NotReleased || st.state != ReplayState::Disabled)
    {
        let r = col_ui.label(
            RichText::new(u.msg().render())
                .size(13.0)
                .color(theme::TEXT_DIM),
        );
        a11y(&col_ui, &r, "mf.start.reason");
    }
    col_ui.add_space(8.0);
    // chips: window | quality | audio (a click opens the details)
    col_ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let tracks = if st.audio.is_empty() {
            3
        } else {
            st.audio.len()
        };
        let window = inp
            .window_label
            .clone()
            .or_else(|| st.source.clone())
            .unwrap_or_else(|| t("start.chip.window-none"));
        let chips = [
            (window, "mf.start.chip.window"),
            ("1080p \u{00B7} 60 FPS".to_string(), "mf.start.chip.quality"),
            (
                Msg::new("start.chip.audio")
                    .num("n", tracks as i64)
                    .render(),
                "mf.start.chip.audio",
            ),
            // 057: the history (how much is kept) and the clip (how much one save takes) are two different lengths, said separately
            (
                Msg::new("start.chip.lengths")
                    .sub("history", length_msg(inp.history_s))
                    .sub("clip", length_msg(inp.save_s))
                    .render(),
                "mf.start.chip.lengths",
            ),
        ];
        for (i, (text, id)) in chips.iter().enumerate() {
            if i > 0 {
                ui.label(RichText::new("|").color(LINE));
            }
            let r = if i == 0 {
                text_chevron(ui, text, 14.5, theme::TEXT_DIM, 24.0)
            } else {
                ui.add(
                    egui::Button::new(RichText::new(text).size(14.5).color(theme::TEXT_DIM))
                        .frame(false),
                )
            }
            .on_hover_text(t("start.chip.hint"));
            a11y(ui, &r, id);
            if r.clicked() {
                acts.push(StartAct::OpenDetails);
            }
        }
    });
    col_ui.add_space(14.0);
    // actions
    let primary = primary_for(st, inp.window_label.is_some() || st.source.is_some());
    col_ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let (text, enabled, act, id) = match primary {
            Primary::OpenLibrary => (
                t("start.btn.open-library"),
                true,
                Some(StartAct::OpenLibrary),
                "mf.start.primary",
            ),
            Primary::TurnOn => (
                t("start.btn.turn-on"),
                true,
                Some(StartAct::TurnOn),
                "mf.start.primary",
            ),
            Primary::ChooseWindow => (
                t("start.btn.choose-window"),
                true,
                Some(StartAct::OpenDetails),
                "mf.start.primary",
            ),
            Primary::Save => {
                let avail = st.available_ms;
                let want = u64::from(inp.save_s) * 1000;
                let len = if avail >= want {
                    length_msg(inp.save_s).render()
                } else {
                    crate::replay_model::fmt_clock(avail)
                };
                (
                    Msg::new("start.btn.save").text("length", len).render(),
                    avail > 0,
                    Some(StartAct::Save),
                    "mf.start.primary",
                )
            }
            Primary::Busy(BusyKind::Saving) => {
                (t("start.btn.saving"), false, None, "mf.start.primary")
            }
            Primary::Busy(BusyKind::Stopping) => {
                (t("start.btn.stopping"), false, None, "mf.start.primary")
            }
            Primary::Busy(BusyKind::Preparing) => {
                (t("start.btn.preparing"), false, None, "mf.start.primary")
            }
            Primary::Details => (
                t("start.btn.details"),
                true,
                Some(StartAct::OpenDetails),
                "mf.start.primary",
            ),
        };
        let chip = if primary == Primary::Save {
            inp.shortcut.clone()
        } else {
            None
        };
        let r = primary_button(ui, &text, chip.as_deref(), enabled);
        a11y(ui, &r, id);
        if let (true, Some(a)) = (r.clicked() && enabled, act) {
            acts.push(a);
        }
        // the quiet second action
        let second = match primary {
            Primary::OpenLibrary => Some((
                t("start.btn.details"),
                StartAct::OpenDetails,
                "mf.start.secondary",
            )),
            Primary::Save | Primary::Busy(_) | Primary::Details
                if st.state != ReplayState::Disabled =>
            {
                Some((
                    t("start.btn.turn-off"),
                    StartAct::TurnOff,
                    "mf.start.secondary",
                ))
            }
            _ => None,
        };
        if let Some((text, a, id)) = second {
            let busy = matches!(primary, Primary::Busy(BusyKind::Stopping));
            let r = ui.add_enabled(
                !busy,
                egui::Button::new(RichText::new(text).size(15.0).strong().color(theme::TEXT))
                    .min_size(Vec2::new(0.0, 52.0))
                    .corner_radius(12.0)
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::new(1.0, LINE)),
            );
            a11y(ui, &r, id);
            if r.clicked() {
                acts.push(a);
            }
        }
    });
    // the result of the last save, in one quiet line (a shorter clip says so)
    if st.last_save.is_some() {
        col_ui.add_space(8.0);
        let ok = matches!(
            st.last_save.map(|l| l.outcome),
            Some(SaveResult::Completed { .. })
        );
        let r = col_ui.label(
            RichText::new(last_save_text(st).render())
                .size(12.5)
                .color(if ok { MINT } else { theme::WARNING }),
        );
        a11y(&col_ui, &r, "mf.start.last-save");
    }
    // --- the dial ----------------------------------------------------------------------------------------------------------------------------
    if dial_r > 0.0 {
        dial(ui, &painter, dial_c, dial_r, inp, acts);
    } else if st.available_ms > 0 {
        // too narrow for the dial: the time stays visible
        painter.text(
            Pos2::new(rect.max.x - 16.0, rect.min.y + 18.0),
            Align2::RIGHT_TOP,
            dial_text(st.available_ms),
            FontId::monospace(18.0),
            AMBER,
        );
    }
}

fn primary_button(
    ui: &mut egui::Ui,
    text: &str,
    shortcut: Option<&str>,
    enabled: bool,
) -> egui::Response {
    let font = FontId::proportional(16.0);
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), ON_AMBER);
    let chip = shortcut.map(|s| {
        ui.painter()
            .layout_no_wrap(s.to_string(), FontId::monospace(12.0), ON_AMBER)
    });
    let w = (g.size().x + 44.0 + chip.as_ref().map_or(0.0, |c| c.size().x + 40.0)).max(230.0);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, 52.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    let fill = if !enabled {
        Color32::from_rgb(0x4A, 0x3A, 0x22)
    } else if resp.is_pointer_button_down_on() {
        Color32::from_rgb(0xE8, 0x8F, 0x1E)
    } else if resp.hovered() {
        Color32::from_rgb(0xFF, 0xB3, 0x55)
    } else {
        AMBER
    };
    let p = ui.painter();
    p.rect_filled(rect, 12.0, fill);
    let text_col = if enabled {
        ON_AMBER
    } else {
        theme::TEXT_DISABLED
    };
    let g = p.layout_no_wrap(text.to_string(), font, text_col);
    p.galley(
        Pos2::new(rect.min.x + 22.0, rect.center().y - g.size().y / 2.0),
        g,
        text_col,
    );
    if let Some(c) = chip {
        let cr = Rect::from_center_size(
            Pos2::new(rect.max.x - 18.0 - c.size().x / 2.0 - 8.0, rect.center().y),
            Vec2::new(c.size().x + 16.0, 26.0),
        );
        p.rect_filled(cr, 6.0, Color32::from_rgba_unmultiplied(0, 0, 0, 36));
        p.rect_stroke(
            cr,
            6.0,
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 70)),
            StrokeKind::Inside,
        );
        p.galley(
            Pos2::new(cr.min.x + 8.0, cr.center().y - c.size().y / 2.0),
            c,
            ON_AMBER,
        );
    }
    if resp.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            14.0,
            Stroke::new(2.0, theme::TEXT),
            StrokeKind::Outside,
        );
    }
    resp
}

fn arc(painter: &egui::Painter, c: Pos2, r: f32, from: f32, to: f32, stroke: Stroke) {
    let steps = (((to - from).abs() / std::f32::consts::TAU) * 120.0)
        .ceil()
        .max(2.0) as usize;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = from + (to - from) * i as f32 / steps as f32;
            Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    painter.add(Shape::line(pts, stroke));
}

fn dial(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    c: Pos2,
    r: f32,
    inp: &StartInput<'_>,
    acts: &mut Vec<StartAct>,
) {
    let st = inp.status;
    let top = -std::f32::consts::FRAC_PI_2;
    // outer thin ring and the scale
    painter.circle_stroke(
        c,
        r,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xFF, 0xA3, 0x32, 60)),
    );
    for i in 0..60 {
        let a = top + std::f32::consts::TAU * i as f32 / 60.0;
        let (long, w) = if i % 5 == 0 {
            (r * 0.075, 1.6)
        } else {
            (r * 0.04, 1.0)
        };
        let (s, e) = (r * 0.97, r * 0.97 - long);
        painter.line_segment(
            [
                Pos2::new(c.x + s * a.cos(), c.y + s * a.sin()),
                Pos2::new(c.x + e * a.cos(), c.y + e * a.sin()),
            ],
            Stroke::new(
                w,
                Color32::from_rgba_unmultiplied(
                    0xFF,
                    0xB8,
                    0x66,
                    if i % 5 == 0 { 170 } else { 90 },
                ),
            ),
        );
    }
    // the ring: the history that exists, as a fraction of the selected length
    let ring_r = r * 0.80;
    painter.circle_stroke(
        c,
        ring_r,
        Stroke::new(r * 0.045, Color32::from_rgb(0x2A, 0x26, 0x20)),
    );
    let frac = dial_fraction(st.available_ms, st.configured_ms);
    if frac > 0.0 {
        arc(
            painter,
            c,
            ring_r,
            top,
            top + std::f32::consts::TAU * frac,
            Stroke::new(r * 0.045, AMBER),
        );
    }
    painter.circle_filled(c, r * 0.70, Color32::from_rgb(0x14, 0x15, 0x1A));
    painter.circle_stroke(c, r * 0.70, Stroke::new(1.0, LINE));
    // the marker at the top
    painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(c.x, c.y - r - 2.0),
            Pos2::new(c.x - 5.0, c.y - r - 10.0),
            Pos2::new(c.x + 5.0, c.y - r - 10.0),
        ],
        AMBER,
        Stroke::NONE,
    ));
    // the clock: constant-width digits, dimmed when nothing is buffered
    let live = st.available_ms > 0;
    let digits = dial_text(st.available_ms);
    let size = (r * 0.40).clamp(22.0, 60.0);
    painter.text(
        Pos2::new(c.x, c.y - r * 0.06),
        Align2::CENTER_CENTER,
        &digits,
        FontId::monospace(size),
        if live {
            theme::TEXT
        } else {
            theme::TEXT_DISABLED
        },
    );
    // the selected length: a separate value, a menu
    let sel = Msg::new("start.dial.history")
        .sub("length", length_msg(inp.history_s))
        .render();
    let rect = Rect::from_center_size(Pos2::new(c.x, c.y + r * 0.40), Vec2::new(r * 1.1, 26.0));
    let resp = ui.interact(
        rect,
        ui.make_persistent_id("mf.start.dial-history"),
        Sense::click(),
    );
    a11y(ui, &resp, "mf.start.dial.history");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &sel));
    let hcol = if resp.hovered() || resp.has_focus() {
        theme::TEXT
    } else {
        theme::TEXT_DIM
    };
    let hg = painter.layout_no_wrap(
        sel.clone(),
        FontId::proportional((r * 0.095).clamp(11.0, 14.0)),
        hcol,
    );
    let hx = rect.center().x - (hg.size().x + 16.0) / 2.0;
    painter.galley(
        Pos2::new(hx, rect.center().y - hg.size().y / 2.0),
        hg.clone(),
        hcol,
    );
    chevron(
        painter,
        Pos2::new(hx + hg.size().x + 11.0, rect.center().y),
        3.6,
        hcol,
    );
    // Task 056: the dial and its length option open the same menu with TWO described fields: how long the history is, and how long the saved clip is
    let popup_id = ui.make_persistent_id("mf.start.dial-history-popup");
    // 056C (L-358): a compact panel — the two groups as wrapped chips instead of two tall lists — that stays inside the window (it flips to the free side),
    // never covers the navigation bar, stays open while both values are chosen, closes on Esc or a click outside, and every chip is reachable by Tab.
    egui::Popup::menu(&resp)
        .id(popup_id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_max_width(340.0);
            let head = |ui: &mut egui::Ui, key: &'static str, id: &str| {
                let l = ui.label(
                    RichText::new(t(key))
                        .size(12.5)
                        .strong()
                        .color(theme::TEXT_DIM),
                );
                a11y(ui, &l, id);
            };
            head(ui, "start.dial.field.history", "mf.start.field.history");
            ui.horizontal_wrapped(|ui| {
                for &secs in inp.history_choices {
                    let label = length_msg(secs).render();
                    let b = ui.selectable_label(secs == inp.history_s, label);
                    a11y(ui, &b, &format!("mf.start.history.{secs}"));
                    if b.clicked() {
                        acts.push(StartAct::SetHistory(secs));
                    }
                }
            });
            ui.separator();
            head(ui, "start.dial.field.save", "mf.start.field.save");
            ui.horizontal_wrapped(|ui| {
                for &secs in inp.save_choices {
                    let label = length_msg(secs).render();
                    let b = ui.selectable_label(secs == inp.save_s, label);
                    a11y(ui, &b, &format!("mf.start.save.{secs}"));
                    if b.clicked() {
                        acts.push(StartAct::SetSave(secs));
                    }
                }
            });
            ui.separator();
            let more = ui.button(t("start.dial.custom"));
            a11y(ui, &more, "mf.start.custom-length");
            if more.clicked() {
                acts.push(StartAct::OpenDetails);
                ui.close();
            }
        });
    let readout = Rect::from_center_size(c, Vec2::splat(r * 1.4));
    let ro = ui.interact(
        readout,
        ui.make_persistent_id("mf.start.dial-readout"),
        Sense::click(),
    );
    if ro.clicked() {
        egui::Popup::toggle_id(ui.ctx(), popup_id);
    }
    ro.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Label,
            true,
            Msg::new("start.dial.hint")
                .text("available", dial_text(st.available_ms))
                .render(),
        )
    });
    ro.on_hover_text(t("start.dial.tip"));
}

// ------------------------------------------------------------------------------------------------------------------------------------------------
// The latest clips
// ------------------------------------------------------------------------------------------------------------------------------------------------

fn recent_section(
    ui: &mut egui::Ui,
    inp: &StartInput<'_>,
    cw: f32,
    cards_h: f32,
    acts: &mut Vec<StartAct>,
) {
    ui.horizontal(|ui| {
        ui.set_width(cw);
        ui.label(
            RichText::new(t("start.recent.title"))
                .size(22.0)
                .strong()
                .color(theme::TEXT),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let r = ui.add(
                egui::Button::new(
                    RichText::new(format!("{}  \u{2192}", t("start.recent.all")))
                        .size(13.5)
                        .color(AMBER),
                )
                .frame(false),
            );
            a11y(ui, &r, "mf.start.all");
            if r.clicked() {
                acts.push(StartAct::ShowAll);
            }
        });
    });
    ui.add_space(12.0);
    if inp.recent.is_empty() {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(cw, 96.0), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 16.0, SURFACE);
        p.rect_stroke(rect, 16.0, Stroke::new(1.0, LINE), StrokeKind::Inside);
        let key = if inp.library_empty {
            "start.recent.empty"
        } else {
            "start.recent.none"
        };
        p.text(
            Pos2::new(rect.min.x + 24.0, rect.center().y - 10.0),
            Align2::LEFT_CENTER,
            t(key),
            FontId::proportional(14.5),
            theme::TEXT_DIM,
        );
        let r = ui.interact(
            Rect::from_min_size(
                Pos2::new(rect.min.x + 24.0, rect.center().y + 6.0),
                Vec2::new(220.0, 26.0),
            ),
            ui.make_persistent_id("mf.start.empty-open"),
            Sense::click(),
        );
        a11y(ui, &r, "mf.start.empty-open");
        r.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, t("start.btn.open-library"))
        });
        p.text(
            Pos2::new(rect.min.x + 24.0, rect.center().y + 19.0),
            Align2::LEFT_CENTER,
            t("start.btn.open-library"),
            FontId::proportional(14.0),
            if r.hovered() { Color32::WHITE } else { AMBER },
        );
        if r.clicked() {
            acts.push(StartAct::OpenLibrary);
        }
        return;
    }
    let mut gap = (cw * 0.03).clamp(12.0, 40.0);
    let n = if cw < 560.0 {
        1
    } else if cw < 860.0 {
        2
    } else {
        3
    };
    let mut card_w = (cw - gap * (n as f32 - 1.0)) / n as f32;
    // a short window: smaller cards (never below 200 points wide) with the freed width spread between them
    let left = cards_h;
    let fit_w = ((left - 62.0) * 16.0 / 9.0).max(200.0);
    if n > 1 && fit_w < card_w {
        card_w = fit_w;
        gap = ((cw - card_w * n as f32) / (n as f32 - 1.0)).max(12.0);
    }
    let row_h = card_w * 9.0 / 16.0 + 62.0;
    let (row, _) = ui.allocate_exact_size(Vec2::new(cw, row_h), Sense::hover());
    for (i, c) in inp.recent.iter().take(n).enumerate() {
        let origin = Pos2::new(row.min.x + i as f32 * (card_w + gap), row.min.y);
        card(ui, c, origin, card_w, i, acts);
    }
}

fn card(
    ui: &mut egui::Ui,
    c: &RecentCard<'_>,
    origin: Pos2,
    w: f32,
    index: usize,
    acts: &mut Vec<StartAct>,
) {
    let rect = Rect::from_min_size(origin, Vec2::new(w, w * 9.0 / 16.0));
    let resp = ui.interact(
        rect,
        ui.make_persistent_id(("mf.start.card", index)),
        Sense::click(),
    );
    a11y(ui, &resp, &format!("mf.start.card.{index}"));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &c.title));
    let p = ui.painter_at(rect);
    match c.texture {
        Some(tex) => {
            egui::Image::new(tex)
                .corner_radius(CornerRadius::same(16))
                .paint_at(ui, rect);
        }
        None => {
            p.rect_filled(rect, 16.0, SURFACE);
            // a drawn triangle, not a font glyph: the system UI font has no U+25B6 and the fallback showed an empty box
            let c = rect.center();
            let r = 15.0;
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(c.x - r * 0.6, c.y - r),
                    Pos2::new(c.x - r * 0.6, c.y + r),
                    Pos2::new(c.x + r, c.y),
                ],
                theme::TEXT_DISABLED,
                Stroke::NONE,
            ));
        }
    }
    p.rect_stroke(
        rect,
        16.0,
        Stroke::new(
            if resp.hovered() || resp.has_focus() {
                2.0
            } else {
                1.0
            },
            if resp.hovered() || resp.has_focus() {
                AMBER
            } else {
                LINE
            },
        ),
        StrokeKind::Inside,
    );
    if !c.duration.is_empty() {
        let g = p.layout_no_wrap(c.duration.clone(), FontId::monospace(12.5), theme::TEXT);
        let br = Rect::from_min_size(
            Pos2::new(rect.max.x - g.size().x - 28.0, rect.max.y - 38.0),
            Vec2::new(g.size().x + 20.0, 26.0),
        );
        p.rect_filled(
            br,
            8.0,
            Color32::from_rgba_unmultiplied(0x10, 0x11, 0x15, 215),
        );
        p.galley(
            Pos2::new(br.min.x + 10.0, br.center().y - g.size().y / 2.0),
            g,
            theme::TEXT,
        );
    }
    if resp.clicked() {
        acts.push(StartAct::OpenClip(c.id));
    }
    let ty = rect.max.y + 8.0;
    for (dy, h, text, col, size, strong) in [
        (0.0, 22.0, &c.title, theme::TEXT, 16.0, true),
        (24.0, 18.0, &c.subtitle, theme::TEXT_DIM, 12.5, false),
    ] {
        let mut line = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    Pos2::new(origin.x, ty + dy),
                    Vec2::new(w - 36.0, h),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let rt = RichText::new(text).size(size).color(col);
        line.add(egui::Label::new(if strong { rt.strong() } else { rt }).truncate());
    }
    let mresp = ui.interact(
        Rect::from_min_size(Pos2::new(origin.x + w - 30.0, ty - 2.0), Vec2::splat(30.0)),
        ui.make_persistent_id(("mf.start.card-menu-btn", index)),
        Sense::click(),
    );
    dots(
        ui.painter(),
        mresp.rect.center(),
        if mresp.hovered() || mresp.has_focus() {
            theme::TEXT
        } else {
            theme::TEXT_DIM
        },
    );
    mresp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("start.clip.open")));
    egui::Popup::menu(&mresp)
        .id(ui.make_persistent_id(("mf.start.card-menu", index)))
        .show(|ui| {
            if ui.button(t("start.clip.open")).clicked() {
                acts.push(StartAct::OpenClip(c.id));
                ui.close();
            }
            if ui.button(t("start.clip.reveal")).clicked() {
                acts.push(StartAct::RevealClip(c.id));
                ui.close();
            }
        });
    a11y(ui, &mresp, &format!("mf.start.card.{index}.menu"));
}
/// The fade and slide of a screen change: `(opacity, vertical offset in points)` at `elapsed` of `total` (full opacity and no offset when `total` is zero).
pub fn transition(elapsed: std::time::Duration, total: std::time::Duration) -> (f32, f32) {
    if total.is_zero() || elapsed >= total {
        return (1.0, 0.0);
    }
    let u = elapsed.as_secs_f32() / total.as_secs_f32();
    let ease = 1.0 - (1.0 - u) * (1.0 - u);
    (ease, (1.0 - ease) * 5.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay_model::{ReplayStatus, SaveReport};

    fn status(state: ReplayState, unavailable: Option<Unavailable>) -> ReplayStatus {
        let mut s = ReplayStatus::disabled(300, unavailable);
        s.state = state;
        s
    }

    #[test]
    fn the_dial_shows_the_history_that_really_exists_in_constant_width_digits() {
        assert_eq!(dial_text(0), "00:00");
        assert_eq!(dial_text(5_000), "00:05");
        assert_eq!(dial_text(299_999), "04:59");
        assert_eq!(dial_text(300_000), "05:00");
        assert_eq!(dial_text(3_725_000), "62:05");
        assert_eq!(dial_text(6_000_000), "01:40:00");
        assert!(dial_text(1).len() == dial_text(599_000).len());
        assert_eq!(dial_fraction(150_000, 300_000), 0.5);
        assert_eq!(dial_fraction(900_000, 300_000), 1.0);
        assert_eq!(dial_fraction(1, 0), 0.0);
    }

    #[test]
    fn the_main_action_follows_the_state_and_a_locked_build_never_offers_a_buffer() {
        let locked = status(ReplayState::Disabled, Some(Unavailable::NotReleased));
        assert_eq!(primary_for(&locked, true), Primary::OpenLibrary);
        assert_eq!(primary_for(&locked, false), Primary::OpenLibrary);
        assert_eq!(
            primary_for(&status(ReplayState::Disabled, None), false),
            Primary::ChooseWindow
        );
        assert_eq!(
            primary_for(&status(ReplayState::Disabled, None), true),
            Primary::TurnOn
        );
        assert_eq!(
            primary_for(&status(ReplayState::Preparing, None), true),
            Primary::Busy(BusyKind::Preparing)
        );
        assert_eq!(
            primary_for(&status(ReplayState::Buffering, None), true),
            Primary::Save
        );
        assert_eq!(
            primary_for(&status(ReplayState::HistoryAvailable, None), true),
            Primary::Save
        );
        assert_eq!(
            primary_for(&status(ReplayState::SavingClip, None), true),
            Primary::Busy(BusyKind::Saving)
        );
        assert_eq!(
            primary_for(&status(ReplayState::Stopping, None), true),
            Primary::Busy(BusyKind::Stopping)
        );
        for s in [
            ReplayState::SourceLost,
            ReplayState::StorageFull,
            ReplayState::Error,
        ] {
            assert_eq!(
                primary_for(&status(s, None), true),
                Primary::Details,
                "{s:?}"
            );
        }
    }

    #[test]
    fn the_wave_is_a_pure_function_of_the_size_and_stays_inside_the_hero() {
        let hero = Rect::from_min_size(Pos2::new(70.0, 100.0), Vec2::new(1220.0, 336.0));
        let c = Pos2::new(1020.0, 268.0);
        let a = wave_lines(hero, c, 143.0);
        let b = wave_lines(hero, c, 143.0);
        assert_eq!(a, b, "deterministic");
        assert!(a.len() >= 12);
        for line in &a {
            for p in line {
                assert!(hero.contains(*p), "{p:?}");
                assert!(
                    ((p.x - c.x).powi(2) + (p.y - c.y).powi(2)).sqrt() >= 143.0,
                    "nothing is drawn over the dial"
                );
            }
        }
    }

    #[test]
    fn the_decoration_is_computed_once_per_size() {
        let mut cache = StartCache::default();
        let ctx = egui::Context::default();
        let st = status(ReplayState::Disabled, Some(Unavailable::NotReleased));
        let inp = StartInput {
            status: &st,
            save_s: 300,
            history_s: 300,
            history_choices: &[60, 300],
            save_choices: &[60, 300],
            window_label: None,
            shortcut: None,
            recent: &[],
            library_empty: true,
        };
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = start_screen(ui, &mut cache, &inp);
                });
            });
            out.textures_delta.clear();
        }
        assert_eq!(
            cache.wave_builds, 1,
            "three frames at one size build the wave once"
        );
    }

    #[test]
    fn the_transition_is_short_bounded_and_absent_when_animations_are_off() {
        use std::time::Duration;
        assert_eq!(transition(Duration::ZERO, Duration::ZERO), (1.0, 0.0));
        let total = Duration::from_millis(150);
        let (a0, o0) = transition(Duration::ZERO, total);
        assert!(a0 < 0.01 && (o0 - 5.0).abs() < 0.01);
        let (a1, o1) = transition(Duration::from_millis(75), total);
        assert!(a1 > 0.5 && a1 < 1.0 && o1 > 0.0 && o1 < 5.0);
        assert_eq!(transition(Duration::from_millis(150), total), (1.0, 0.0));
    }

    #[test]
    fn layout_numbers_follow_the_reference_window() {
        assert_eq!(nav_height(820.0).round(), 76.0);
        assert!((300.0..=340.0).contains(&hero_height(820.0)));
        assert_eq!(hero_height(2000.0), 340.0);
        assert!(
            hero_height(427.0) < 300.0,
            "057: the hero is shorter in a small window"
        );
        assert!(nav_height(300.0) >= 50.0);
        assert!(
            (margin(1360.0) - 54.4).abs() < 0.1,
            "about 4 % (057: 48-56 points at 1360)"
        );
    }

    /// All text the hero paints for a status (the screen is run headless; nothing is started).
    fn painted(
        st: &ReplayStatus,
        shortcut: Option<&str>,
        lang: localization::Lang,
        w: f32,
        h: f32,
    ) -> Vec<String> {
        localization::set_current(lang);
        let ctx = egui::Context::default();
        let mut cache = StartCache::default();
        let inp = StartInput {
            status: st,
            save_s: 300,
            history_s: 300,
            history_choices: &[60, 300],
            save_choices: &[60, 300],
            window_label: None,
            shortcut: shortcut.map(String::from),
            recent: &[],
            library_empty: false,
        };
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = start_screen(ui, &mut cache, &inp);
            });
        });
        out.textures_delta.clear();
        fn walk(s: &Shape, acc: &mut Vec<String>) {
            match s {
                Shape::Text(t) => acc.push(t.galley.text().to_string()),
                Shape::Vec(v) => v.iter().for_each(|x| walk(x, acc)),
                _ => {}
            }
        }
        let mut acc = Vec::new();
        for c in &out.shapes {
            walk(&c.shape, &mut acc);
        }
        acc
    }

    fn live(state: ReplayState, available_s: u64) -> ReplayStatus {
        let mut s = status(state, None);
        s.available_ms = available_s * 1000;
        s.source = Some("Test window".into());
        s
    }

    #[test]
    fn every_state_says_what_is_true_in_both_languages() {
        use localization::Lang;
        let has = |v: &[String], needle: &str| v.iter().any(|s| s.contains(needle));
        for lang in [Lang::PL, Lang::EN] {
            // the locked build: an honest state, no buffer, no shortcut, the useful substitute is the Library
            let locked = painted(
                &status(ReplayState::Disabled, Some(Unavailable::NotReleased)),
                Some("Ctrl+Shift+F10"),
                lang,
                1360.0,
                820.0,
            );
            let open = if lang == Lang::PL {
                "Otwórz Bibliotekę"
            } else {
                "Open Library"
            };
            assert!(has(&locked, open), "{lang:?}: {locked:?}");
            assert!(
                !locked
                    .iter()
                    .any(|s| s.to_lowercase().contains("ctrl+shift+f10")),
                "a locked build shows no shortcut: {locked:?}"
            );
            assert!(
                !locked
                    .iter()
                    .any(|s| s.contains("Zapisz ostatnie") || s.contains("Save the last")),
                "{locked:?}"
            );
            assert!(
                !locked
                    .iter()
                    .any(|s| s.to_lowercase().contains("aktywny")
                        || s.to_lowercase().contains("active")),
                "no false active state: {locked:?}"
            );
            // collecting: the button says how much can really be saved now, the shortcut appears only when it was given as working
            let part = painted(
                &live(ReplayState::Buffering, 90),
                Some("Ctrl+Shift+F10"),
                lang,
                1360.0,
                820.0,
            );
            assert!(
                has(&part, "1:30"),
                "{lang:?} collecting shows the real amount: {part:?}"
            );
            assert!(has(&part, "Ctrl+Shift+F10"), "{part:?}");
            assert!(
                has(&part, "01:30"),
                "the dial shows the real history: {part:?}"
            );
            let nokey = painted(&live(ReplayState::Buffering, 90), None, lang, 1360.0, 820.0);
            assert!(
                !has(&nokey, "Ctrl+"),
                "no working shortcut, no shortcut text: {nokey:?}"
            );
            // full buffer: the selected length
            let full = painted(
                &live(ReplayState::HistoryAvailable, 300),
                Some("Ctrl+Shift+F10"),
                lang,
                1360.0,
                820.0,
            );
            assert!(
                has(
                    &full,
                    if lang == Lang::PL {
                        "Zapisz ostatnie 5 min"
                    } else {
                        "Save the last 5 min"
                    }
                ),
                "{full:?}"
            );
            assert!(has(&full, "05:00"), "{full:?}");
            // saving: shown, not clickable (the text is the progress word)
            let saving = painted(
                &live(ReplayState::SavingClip, 300),
                None,
                lang,
                1360.0,
                820.0,
            );
            assert!(
                has(
                    &saving,
                    if lang == Lang::PL {
                        "Zapisywanie…"
                    } else {
                        "Saving…"
                    }
                ),
                "{saving:?}"
            );
            // the failures lead to the details, never to a save button
            for st in [
                ReplayState::SourceLost,
                ReplayState::StorageFull,
                ReplayState::Error,
            ] {
                let v = painted(&live(st, 0), Some("Ctrl+Shift+F10"), lang, 1360.0, 820.0);
                assert!(
                    has(
                        &v,
                        if lang == Lang::PL {
                            "Szczegóły"
                        } else {
                            "Details"
                        }
                    ),
                    "{st:?}: {v:?}"
                );
                assert!(
                    !v.iter()
                        .any(|s| s.contains("Zapisz ostatnie") || s.contains("Save the last")),
                    "{st:?}: {v:?}"
                );
            }
        }
    }

    #[test]
    fn small_windows_keep_the_main_action_and_the_clock() {
        use localization::Lang;
        for (w, h) in [
            (1280.0, 720.0),
            (1920.0, 1080.0),
            (900.0, 700.0),
            (560.0, 700.0),
            (420.0, 700.0),
        ] {
            let v = painted(
                &live(ReplayState::HistoryAvailable, 300),
                Some("Ctrl+Shift+F10"),
                Lang::EN,
                w,
                h,
            );
            assert!(
                v.iter().any(|s| s.contains("Save the last 5 min")),
                "{w}x{h}: {v:?}"
            );
            assert!(v.iter().any(|s| s.contains("05:00")), "{w}x{h}: {v:?}");
        }
    }
    /// One frame of the bar and the Start screen with the accessibility tree on; returns the ids of the tree, the id that has the focus and the actions.
    fn frame(
        ctx: &egui::Context,
        cache: &mut StartCache,
        screen: &mut Screen,
        st: &ReplayStatus,
        cards: &[RecentCard<'_>],
        events: Vec<egui::Event>,
    ) -> (Vec<String>, Option<String>, Vec<StartAct>) {
        let inp = StartInput {
            status: st,
            save_s: 300,
            history_s: 300,
            history_choices: &[60, 300],
            save_choices: &[60, 300],
            window_label: None,
            shortcut: None,
            recent: cards,
            library_empty: false,
        };
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360.0, 820.0))),
            events,
            ..Default::default()
        };
        let mut acts = Vec::new();
        let mut out = ctx.run_ui(raw, |ui| {
            egui::Panel::top("nav").exact_size(76.0).show(ui, |ui| {
                let _ = nav_bar(ui, screen, None, &NavStatus::default());
            });
            egui::CentralPanel::default().show(ui, |ui| {
                acts = start_screen(ui, cache, &inp);
            });
        });
        out.textures_delta.clear();
        let (mut ids, mut focus) = (Vec::new(), None);
        if let Some(u) = out.platform_output.accesskit_update {
            ids = u
                .nodes
                .iter()
                .filter_map(|(_, n)| n.author_id().map(str::to_string))
                .collect();
            focus = u
                .nodes
                .iter()
                .find(|(id, _)| *id == u.focus)
                .and_then(|(_, n)| n.author_id().map(str::to_string));
        }
        (ids, focus, acts)
    }

    fn key(k: egui::Key, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key: k,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn the_start_screen_has_stable_ids_and_the_main_action_works_from_the_keyboard() {
        localization::set_current(localization::Lang::EN);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut cache = StartCache::default();
        let mut screen = Screen::Start;
        let st = status(ReplayState::Disabled, Some(Unavailable::NotReleased));
        let card = RecentCard {
            id: 7,
            title: "Clip".into(),
            subtitle: "1 MB".into(),
            duration: "0:10".into(),
            texture: None,
        };
        let cards = [card];
        let (mut ids, mut focus, _) = frame(&ctx, &mut cache, &mut screen, &st, &cards, vec![]);
        for _ in 0..2 {
            (ids, focus, _) = frame(&ctx, &mut cache, &mut screen, &st, &cards, vec![]);
        }
        for want in [
            "mf.nav.start",
            "mf.nav.library",
            "mf.nav.recording",
            "mf.nav.settings",
            "mf.start.status",
            "mf.start.title",
            "mf.start.reason",
            "mf.start.chip.window",
            "mf.start.chip.quality",
            "mf.start.chip.audio",
            "mf.start.primary",
            "mf.start.secondary",
            "mf.start.dial.history",
            "mf.start.all",
            "mf.start.card.0",
            "mf.start.card.0.menu",
        ] {
            assert!(ids.iter().any(|i| i == want), "missing id {want}: {ids:?}");
        }
        // Tab walks through the controls; the main action is reachable and Enter activates it
        let mut seen = Vec::new();
        let mut acts = Vec::new();
        for _ in 0..30 {
            let (_, f, _) = frame(
                &ctx,
                &mut cache,
                &mut screen,
                &st,
                &cards,
                vec![key(egui::Key::Tab, true), key(egui::Key::Tab, false)],
            );
            if let Some(f) = f {
                if !seen.contains(&f) {
                    seen.push(f.clone());
                }
                if f == "mf.start.primary" {
                    focus = Some(f);
                    break;
                }
            }
        }
        assert_eq!(
            focus.as_deref(),
            Some("mf.start.primary"),
            "Tab reaches the main action: {seen:?}"
        );
        for events in [
            vec![key(egui::Key::Enter, true)],
            vec![key(egui::Key::Enter, false)],
            vec![],
        ] {
            let (_, _, a) = frame(&ctx, &mut cache, &mut screen, &st, &cards, events);
            acts.extend(a);
        }
        assert!(
            acts.contains(&StartAct::OpenLibrary),
            "Enter on the focused main action: {acts:?}"
        );
        // the nav tabs come BEFORE the content in the focus order and are real buttons of the tree
        assert!(seen.iter().any(|s| s.starts_with("mf.nav.")), "{seen:?}");
    }
    #[test]
    fn screens_have_stable_names() {
        for s in [Screen::Start, Screen::Library, Screen::Recording] {
            assert_eq!(Screen::parse(s.key()), Some(s));
        }
        assert_eq!(Screen::parse("x"), None);
        let _ = SaveReport {
            requested_ms: 0,
            actual_ms: 0,
            outcome: SaveResult::Cancelled,
        };
    }
    /// One frame of the bar alone with the given status and pointer events; returns the ids and what the bar reported.
    fn nav_frame(
        ctx: &egui::Context,
        screen: &mut Screen,
        status: &NavStatus,
        events: Vec<egui::Event>,
    ) -> (Vec<(String, egui::Rect)>, Option<NavAct>) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 640.0))),
            events,
            ..Default::default()
        };
        let mut act = None;
        let mut out = ctx.run_ui(raw, |ui| {
            egui::Panel::top("nav").exact_size(76.0).show(ui, |ui| {
                act = nav_bar(ui, screen, None, status);
            });
        });
        out.textures_delta.clear();
        let mut ids = Vec::new();
        if let Some(u) = out.platform_output.accesskit_update {
            for (_, n) in &u.nodes {
                if let (Some(id), Some(b)) = (n.author_id(), n.bounds()) {
                    ids.push((
                        id.to_string(),
                        Rect::from_min_max(
                            Pos2::new(b.x0 as f32, b.y0 as f32),
                            Pos2::new(b.x1 as f32, b.y1 as f32),
                        ),
                    ));
                }
            }
        }
        (ids, act)
    }

    fn press_at(
        ctx: &egui::Context,
        screen: &mut Screen,
        st: &NavStatus,
        id: &str,
    ) -> (Option<NavAct>, Screen) {
        let (ids, _) = nav_frame(ctx, screen, st, vec![]);
        let at = ids
            .iter()
            .find(|(i, _)| i == id)
            .unwrap_or_else(|| {
                panic!(
                    "{id} is on the bar: {:?}",
                    ids.iter().map(|(i, _)| i).collect::<Vec<_>>()
                )
            })
            .1
            .center();
        let mut got = None;
        for ev in [
            vec![egui::Event::PointerMoved(at)],
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let (_, a) = nav_frame(ctx, screen, st, ev);
            got = got.or(a);
        }
        (got, *screen)
    }

    #[test]
    fn the_nav_bar_shows_a_running_recording_and_its_stop_from_every_screen() {
        localization::set_current(localization::Lang::PL);
        for start in [Screen::Start, Screen::Library, Screen::Recording] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let mut screen = start;
            let idle = NavStatus::default();
            let (ids, _) = nav_frame(&ctx, &mut screen, &idle, vec![]);
            assert!(
                !ids.iter()
                    .any(|(i, _)| i.starts_with("mf.nav.rec-") || i == "mf.nav.editing"),
                "an idle app shows no status chips"
            );
            let running = NavStatus {
                recording: Some(("Nagrywanie".into(), true)),
                editing: None,
            };
            let _ = nav_frame(&ctx, &mut screen, &running, vec![]);
            let (got, _) = press_at(&ctx, &mut screen, &running, "mf.nav.rec-stop");
            assert_eq!(
                got,
                Some(NavAct::StopRecording),
                "Stop is reachable from {start:?}"
            );
            // the chip itself leads to the recording screen
            let (_, now) = press_at(&ctx, &mut screen, &running, "mf.nav.rec-status");
            assert_eq!(now, Screen::Recording);
            // a recording that is already stopping offers no second stop
            let stopping = NavStatus {
                recording: Some(("Zatrzymywanie".into(), false)),
                editing: None,
            };
            let (ids, _) = nav_frame(&ctx, &mut screen, &stopping, vec![]);
            assert!(
                !ids.iter().any(|(i, _)| i == "mf.nav.rec-stop"),
                "no stop while stopping"
            );
        }
    }

    #[test]
    fn the_nav_bar_leads_back_to_an_edit_that_is_open_or_saving() {
        localization::set_current(localization::Lang::PL);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut screen = Screen::Start;
        let st = NavStatus {
            recording: None,
            editing: Some("Edycja klipu".into()),
        };
        let _ = nav_frame(&ctx, &mut screen, &st, vec![]);
        let (_, now) = press_at(&ctx, &mut screen, &st, "mf.nav.editing");
        assert_eq!(
            now,
            Screen::Library,
            "the chip leads back to the edit (it lives on the Library)"
        );
    }
}
