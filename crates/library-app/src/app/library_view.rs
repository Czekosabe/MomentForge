//! The three views of the Library screen (057): browsing (the clips own the area), the player (a clip is open) and the editor (drawn by `editor_ui`).
//!
//! Nothing here has a controller of its own: every control calls the same methods of `App` as before the redesign (`open_selected`, `request_open`,
//! the player commands, `editor.begin`, the organisation panel). The views only decide where those controls are.

use super::*;

/// The tabs of the tool column of the player.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum PlayerTab {
    #[default]
    Audio,
    Notes,
    Info,
}

/// Which of the three views the Library shows now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum LibMode {
    Browse,
    Player,
    Editor,
}

/// Narrower windows than this (points) show the tools instead of the picture, not beside it.
const PLAYER_STACK_W: f32 = 620.0;
/// From this width the master volume stands on the row of play / pause.
const PLAYER_ONE_ROW_W: f32 = 700.0;
/// Width of the tool column of the player.
const PLAYER_TOOLS_W: f32 = 348.0;

impl App {
    /// The view of the Library: the editor wins (it hides the tree and the player's tools), then the player while a clip is open and shown.
    pub(super) fn lib_mode(&self) -> LibMode {
        if self.editor.is_active() {
            LibMode::Editor
        } else if self.preview_user_open && self.opened_path.is_some() {
            LibMode::Player
        } else {
            LibMode::Browse
        }
    }

    /// Back to browsing: playback is paused (a page change never leaves a sound behind), the open clip, the selection, the filters and the scroll
    /// position stay as they were.
    fn leave_player(&mut self) {
        if self.video.info().playing {
            self.video.send(VCmd::Pause);
        }
        self.preview_user_open = false;
    }

    pub(super) fn library_screen(&mut self, ui: &mut egui::Ui) {
        let win_w = ui.ctx().content_rect().width();
        let narrow = win_w < SMALL_WINDOW_W;
        let mode = self.lib_mode();
        let mut left_r = Rect::NOTHING;
        let mut right_r = Rect::NOTHING;
        match mode {
            LibMode::Browse => {
                if !narrow || self.nav_open {
                    left_r = egui::Panel::left("folders")
                        .default_size(212.0)
                        .size_range(180.0..=320.0)
                        .show(ui, |ui| self.folder_panel(ui))
                        .response
                        .rect;
                }
                if self.selected.is_some() {
                    egui::Panel::bottom("selection")
                        .resizable(false)
                        .show(ui, |ui| self.selection_bar(ui));
                    if self.details_open {
                        right_r = egui::Panel::right("clip-details")
                            .resizable(false)
                            .exact_size((win_w * 0.34).clamp(250.0, 360.0))
                            .show(ui, |ui| self.details_panel(ui))
                            .response
                            .rect;
                    }
                }
            }
            LibMode::Player => {
                let side = egui::Margin::symmetric(if narrow { 12 } else { 24 }, 6);
                let frame = egui::Frame::new()
                    .fill(crate::theme::BG_APP)
                    .inner_margin(side);
                egui::Panel::top("player-header")
                    .resizable(false)
                    .frame(frame)
                    .show(ui, |ui| self.player_header(ui, narrow));
                egui::Panel::bottom("player-transport")
                    .resizable(false)
                    .frame(frame)
                    .show(ui, |ui| {
                        let info = self.video.info();
                        self.transport_under_picture(ui, &info);
                    });
                // below this width the tools take the place of the picture (the transport and the header stay)
                if self.tools_cover_picture(win_w) {
                } else if !narrow || self.tools_open {
                    let w = if narrow {
                        (win_w * 0.5).clamp(260.0, PLAYER_TOOLS_W)
                    } else {
                        PLAYER_TOOLS_W
                    };
                    right_r = egui::Panel::right("player-tools")
                        .resizable(false)
                        .exact_size(w)
                        .show(ui, |ui| self.player_tools(ui))
                        .response
                        .rect;
                }
            }
            LibMode::Editor => {}
        }
        self.review.root = (
            ui.max_rect().min.x,
            ui.max_rect().max.x,
            ui.ctx().content_rect().max.x,
        );
        self.review.panels = (
            left_r.min.x,
            left_r.max.x,
            right_r.min.x,
            right_r.max.x,
            ui.available_rect_before_wrap().min.x,
            ui.available_rect_before_wrap().max.x,
        );
        match mode {
            LibMode::Editor => {
                egui::CentralPanel::default().show(ui, |ui| {
                    let info = self.video.info();
                    let mut cmds = Vec::new();
                    self.editor.master = self.ui_master;
                    self.editor
                        .show(ui, &info, self.preview.as_ref(), &mut |c| cmds.push(c));
                    for c in cmds {
                        if let VCmd::SetMaster { gain, muted } = c {
                            self.ui_master = (gain, muted);
                        }
                        self.video.send(c);
                    }
                });
            }
            LibMode::Player => {
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new().fill(crate::theme::BG_APP).inner_margin(
                            egui::Margin::symmetric(if narrow { 12 } else { 24 }, 10),
                        ),
                    )
                    .show(ui, |ui| {
                        if self.tools_cover_picture(win_w) {
                            self.player_tools(ui);
                        } else {
                            self.player_picture(ui);
                        }
                    });
            }
            LibMode::Browse => {
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(crate::theme::BG_APP)
                            .inner_margin(egui::Margin::symmetric(if narrow { 12 } else { 16 }, 6)),
                    )
                    .show(ui, |ui| {
                        self.review.preview_rect = (ui.max_rect().min.x, 0.0);
                        // what an earlier session left behind stays visible without a selected clip: unfinished saves, a stored edit, a notice
                        if let Some(n) = &self.editor.notice {
                            ui.colored_label(crate::theme::WARNING, n);
                        }
                        if let Some(n) = &self.notice {
                            ui.colored_label(crate::theme::WARNING, n);
                        }
                        self.editor.unfinished_ui(ui);
                        if let Some(clip) = self.editor.recovery_ui(ui) {
                            self.editor.begin(&self.ctx, clip);
                        }
                        if let Some((ids, game)) = self.org.bulk_bar(ui) {
                            self.lib.send(Cmd::SetClipGame(ids, Some(game)));
                        }
                        self.grid(ui);
                    });
            }
        }
    }

    /// The bar under the grid while a clip is selected: what it is, the actions that were in the preview column, and the details on demand.
    fn selection_bar(&mut self, ui: &mut egui::Ui) {
        let Some(c) = self.selected.clone() else {
            return;
        };
        let info = self.video.info();
        self.review.preview_rect = (ui.max_rect().min.x, ui.max_rect().width());
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(c.file_name.as_str())
                        .strong()
                        .size(15.0),
                )
                .truncate(),
            )
            .on_hover_text(c.file_name.as_str());
            ui.colored_label(
                GREY,
                format!(
                    "{} · {} · {}",
                    dur_text(c.duration_ms),
                    size_text(c.size_bytes),
                    c.game.clone().unwrap_or_else(|| t("lib.nogame"))
                ),
            );
        });
        ui.horizontal_wrapped(|ui| {
            let can_open = !info.open
                || self.selected.as_ref().map(|r| r.path.as_str()) != self.opened_path.as_deref();
            if ui
                .add_enabled(can_open, crate::theme::primary_button(t("lib.open")))
                .clicked()
            {
                self.open_selected();
            }
            if self.opened_path.is_some()
                && !self.preview_user_open
                && ui
                    .button(t("lib.return"))
                    .on_hover_text(t("lib.return.hint"))
                    .clicked()
            {
                self.preview_user_open = true;
            }
            if ui
                .button(t("lib.reveal"))
                .on_hover_text(t("lib.reveal.hint"))
                .clicked()
                && let Err(e) = crate::explorer::reveal(std::path::Path::new(&c.path))
            {
                self.notice = Some(
                    Msg::new("notice.reveal")
                        .text("why", e.to_string())
                        .render(),
                );
            }
            self.edit_button(ui, &t("lib.edit"));
            if ui
                .selectable_label(self.details_open, t("lib.details"))
                .on_hover_text(t("lib.details.hint"))
                .clicked()
            {
                self.details_open = !self.details_open;
            }
        });
        if let Some(n) = &self.notice {
            ui.colored_label(crate::theme::WARNING, n);
        }
    }

    /// The details of the selected clip: a column with the whole height of the window, so the content can be read.
    fn details_panel(&mut self, ui: &mut egui::Ui) {
        let Some(c) = self.selected.clone() else {
            return;
        };
        ui.horizontal(|ui| {
            ui.strong(t("lib.details"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(t("lib.details.close")).clicked() {
                    self.details_open = false;
                }
            });
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.info_block(ui, &c);
                ui.separator();
                if let Some(row) = self.selected.clone() {
                    self.org.details(ui, &row);
                }
            });
    }

    /// "Edytuj klip": opens the editor for the selected clip when it is editable (same conditions as before the redesign).
    fn edit_button(&mut self, ui: &mut egui::Ui, label: &str) {
        let editable = self.selected.as_ref().is_some_and(|r| {
            r.state == ClipState::Available
                && !matches!(r.meta_state, MetaState::Damaged | MetaState::Unsupported)
                // the player edits the clip that is open: a different selected clip must be opened first
                && (self.opened_path.is_none()
                    || self.opened_path.as_deref() == Some(r.path.as_str())
                    || !self.preview_user_open)
        });
        if ui
            .add_enabled(
                editable && !self.editor.is_active(),
                egui::Button::new(egui::RichText::new(label).strong())
                    .stroke(egui::Stroke::new(1.0, crate::theme::ACCENT)),
            )
            .on_hover_text(t("lib.edit.hint"))
            .clicked()
            && let Some(r) = self.selected.clone()
        {
            self.editor.begin(
                &self.ctx,
                crate::editor_ui::ClipRef {
                    path: PathBuf::from(&r.path),
                    name: r.file_name.clone(),
                    identity: r.identity.clone(),
                    codec: r.video_codec.clone(),
                },
            );
        }
    }

    // ---- the player ------------------------------------------------------------------------------------------------------------------------

    fn tools_cover_picture(&self, win_w: f32) -> bool {
        self.tools_open && win_w < PLAYER_STACK_W
    }

    fn player_header(&mut self, ui: &mut egui::Ui, narrow: bool) {
        let info = self.video.info();
        if !info.open || self.ui_tracks.len() != info.tracks.len() {
            // a new clip: start from what the player reports (gain 1, not muted)
            self.ui_tracks = info.tracks.iter().map(|t| (t.gain, t.muted)).collect();
        }
        let title = self
            .opened_path
            .as_deref()
            .and_then(|p| std::path::Path::new(p).file_name())
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        // the actions take their room first; the name gets what is left and is cut there (the whole name is in the hover text)
        ui.horizontal(|ui| {
            if ui
                .button(t("pl.back"))
                .on_hover_text(t("pl.back.hint"))
                .clicked()
            {
                self.leave_player();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if narrow {
                    ui.menu_button(t("pl.more"), |ui| {
                        self.reveal_button(ui);
                    });
                    if ui
                        .selectable_label(self.tools_open, t("pl.tools"))
                        .on_hover_text(t("pl.tools.hint"))
                        .clicked()
                    {
                        self.tools_open = !self.tools_open;
                    }
                    self.edit_button(ui, &t("lib.edit"));
                } else {
                    self.edit_button(ui, &t("lib.edit"));
                    self.reveal_button(ui);
                    if info.open && info.duration_s > 0.0 {
                        ui.colored_label(
                            GREY,
                            format!(
                                "{} · {}×{}",
                                clock_text(info.duration_s),
                                info.src_size.0,
                                info.src_size.1
                            ),
                        );
                    }
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(title.as_str()).strong().size(20.0))
                            .truncate(),
                    )
                    .on_hover_text(title.as_str());
                });
            });
        });
        if let Some(n) = &self.notice {
            ui.colored_label(crate::theme::WARNING, n);
        }
        if let Some(n) = &self.editor.notice {
            ui.colored_label(crate::theme::WARNING, n);
        }
    }

    fn reveal_button(&mut self, ui: &mut egui::Ui) {
        if ui
            .button(t("lib.reveal"))
            .on_hover_text(t("lib.reveal.hint"))
            .clicked()
            && let Some(p) = self.opened_path.clone()
            && let Err(e) = crate::explorer::reveal(std::path::Path::new(&p))
        {
            self.notice = Some(format!("Explorer: {e}"));
        }
    }

    fn player_picture(&mut self, ui: &mut egui::Ui) {
        let info = self.video.info();
        self.review.preview_rect = (ui.max_rect().min.x, ui.max_rect().width());
        // the picture: as large as the area allows, keeping the proportions; the seek bar and the transport sit right under it
        let avail = ui.available_size();
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(avail.x, avail.y.max(60.0)), Sense::hover());
        ui.painter().rect_filled(rect, 12.0, Color32::BLACK);
        match (&self.preview, info.open) {
            (Some(t), true) => {
                let sz = t.size_vec2();
                let s = (rect.width() / sz.x).min(rect.height() / sz.y);
                ui.painter().image(
                    t.id(),
                    Rect::from_center_size(rect.center(), sz * s),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            _ => {
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    t("pl.opening"),
                    FontId::proportional(14.0),
                    crate::theme::TEXT_DIM,
                );
            }
        }
    }

    /// The seek bar, the time, play / pause, Stop, Close and the master volume: one block, right under the picture.
    fn transport_under_picture(&mut self, ui: &mut egui::Ui, info: &video::Info) {
        let panel_w = ui.available_width();
        if info.open && info.duration_s > 0.0 {
            // the seek bar shows the dragged position while dragging and the player's (audio-master) position otherwise
            let mut pos = if self.seek_drag {
                self.seek_pos
            } else {
                (info.pos_s / info.duration_s).clamp(0.0, 1.0) as f32
            };
            // rail widths are derived from the panel width but only ever scoped, so the panel can shrink again (no feedback growth)
            let r = ui
                .scope(|ui| {
                    ui.spacing_mut().slider_width = (panel_w - 24.0).max(60.0);
                    ui.add(egui::Slider::new(&mut pos, 0.0..=1.0).show_value(false))
                })
                .inner;
            if r.dragged() {
                self.seek_drag = true;
                self.seek_pos = pos;
                // fast preview while dragging (nearest access point, throttled); the exact seek follows when the button is released
                if self
                    .seek_preview_at
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(120))
                {
                    self.seek_preview_at = Some(Instant::now());
                    self.seek_tag += 1;
                    self.video.send(VCmd::SeekPreview {
                        t: (f64::from(pos) * info.duration_s * 1e7) as i64,
                        tag: self.seek_tag,
                    });
                }
            }
            if r.drag_stopped() || (r.changed() && !r.dragged()) {
                self.seek_drag = false;
                self.seek_preview_at = None;
                self.seek_tag += 1;
                self.seek_t = Some((self.seek_tag, Instant::now()));
                self.video.send(VCmd::Seek {
                    t: (f64::from(pos) * info.duration_s * 1e7) as i64,
                    tag: self.seek_tag,
                });
            }
        } else {
            ui.add_space(22.0);
        }
        let shown = if self.seek_drag {
            f64::from(self.seek_pos) * info.duration_s
        } else {
            info.pos_s
        };
        ui.horizontal(|ui| {
            let label = if info.playing {
                t("pl.pause")
            } else if info.ended {
                t("pl.restart")
            } else {
                t("pl.play")
            };
            if ui
                .add_enabled(info.open, crate::theme::primary_button(label))
                .clicked()
            {
                self.video.send(if info.playing {
                    VCmd::Pause
                } else {
                    VCmd::Play
                });
            }
            if ui
                .add_enabled(info.open, egui::Button::new(t("pl.stop")))
                .on_hover_text(t("pl.stop.hint"))
                .clicked()
            {
                self.video.send(VCmd::Stop);
            }
            if info.ended && panel_w > 900.0 {
                ui.colored_label(GREY, t("pl.ended"));
            }
            ui.monospace(format!(
                "{} / {}",
                clock_text(shown),
                clock_text(info.duration_s)
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(info.open, egui::Button::new(t("pl.close")))
                    .on_hover_text(t("pl.close.hint"))
                    .clicked()
                {
                    self.opened_path = None;
                    self.video.send(VCmd::Close);
                    self.leave_player();
                }
                if panel_w >= PLAYER_ONE_ROW_W {
                    self.master_volume(ui, panel_w);
                }
            });
        });
        if panel_w < PLAYER_ONE_ROW_W {
            ui.horizontal(|ui| self.master_volume(ui, panel_w));
        }
    }

    /// Master volume and mute (kept across clips).
    fn master_volume(&mut self, ui: &mut egui::Ui, panel_w: f32) {
        ui.spacing_mut().slider_width = (panel_w * 0.18).clamp(60.0, 160.0);
        let mut changed = ui
            .add(
                egui::Slider::new(&mut self.ui_master.0, 0.0..=2.0)
                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                    .text(t("pl.volume")),
            )
            .changed();
        changed |= ui
            .checkbox(&mut self.ui_master.1, t("pl.mute"))
            .on_hover_text(t("pl.mute.hint"))
            .changed();
        if changed {
            self.video.send(VCmd::SetMaster {
                gain: self.ui_master.0,
                muted: self.ui_master.1,
            });
        }
    }

    /// The tool column of the player: Sound / Notes and tags / Information.
    fn player_tools(&mut self, ui: &mut egui::Ui) {
        let info = self.video.info();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (t, label) in [
                (PlayerTab::Audio, t("pl.tab.audio")),
                (PlayerTab::Notes, t("pl.tab.notes")),
                (PlayerTab::Info, t("pl.tab.info")),
            ] {
                ui.selectable_value(&mut self.player_tab, t, label);
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| match self.player_tab {
                PlayerTab::Audio => self.audio_tab(ui, &info),
                PlayerTab::Notes => {
                    if let Some(row) = self.opened_row() {
                        self.org.details(ui, &row);
                    } else {
                        ui.colored_label(GREY, t("pl.notes.none"));
                    }
                }
                PlayerTab::Info => {
                    if let Some(c) = self.opened_row() {
                        self.info_block(ui, &c);
                    } else if let Some(p) = &self.opened_path {
                        ui.colored_label(GREY, t("pl.info.outside"));
                        ui.label(p.as_str());
                    }
                    ui.separator();
                    if info.open && !info.backend.is_empty() {
                        ui.colored_label(
                            GREY,
                            Msg::new("pl.info.decoder")
                                .text("name", video::backend_name(&info.backend))
                                .render(),
                        );
                    }
                    ui.checkbox(&mut self.ffmpeg_mode, t("pl.ffmpeg"))
                        .on_hover_text(t("pl.ffmpeg.hint"));
                }
            });
    }

    /// The library row of the clip that is open (when it is the selected one).
    fn opened_row(&self) -> Option<ClipRow> {
        self.selected
            .as_ref()
            .filter(|r| self.opened_path.as_deref() == Some(r.path.as_str()))
            .cloned()
    }

    fn audio_tab(&mut self, ui: &mut egui::Ui, info: &video::Info) {
        ui.horizontal(|ui| {
            ui.heading(t("pl.mixer"));
            ui.colored_label(
                GREY,
                Msg::new("pl.tracks")
                    .num("count", info.tracks.len() as i64)
                    .render(),
            );
        });
        ui.colored_label(GREY, t("pl.mixer.help"));
        if !info.open {
            return;
        }
        let rail = (ui.available_width() - 215.0).clamp(60.0, 180.0);
        // audio tracks: independent mute and gain; the name is the one the recorder wrote, never a guessed role
        if info.tracks.is_empty() {
            ui.colored_label(GREY, t("pl.notracks"));
        }
        for (i, t) in info.tracks.iter().enumerate() {
            let Some(edit) = self.ui_tracks.get_mut(i) else {
                break;
            };
            let mut ch = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().slider_width = rail;
                ch |= ui
                    .checkbox(&mut edit.1, "")
                    .on_hover_text(localization::t("pl.track.mute"))
                    .changed();
                let label = t.neutral.map_or_else(
                    || t.label.clone(),
                    |n| {
                        Msg::new("pl.track.neutral")
                            .num("number", n as i64)
                            .render()
                    },
                );
                let name = if t.by_rule {
                    format!("{label} ≈")
                } else {
                    label
                };
                ui.add(egui::Label::new(name).truncate())
                    .on_hover_text(if t.by_rule {
                        format!("{}\n{}", t.detail, localization::t("pl.track.by-rule"))
                    } else if t.unverified {
                        format!("{}\n{}", t.detail, localization::t("pl.track.unverified"))
                    } else {
                        t.detail.render()
                    });
                ch |= ui
                    .add_enabled(
                        t.problem.is_none(),
                        egui::Slider::new(&mut edit.0, 0.0..=2.0)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    )
                    .changed();
            });
            if let Some(p) = &t.problem {
                ui.colored_label(crate::theme::WARNING, p.render());
            }
            if ch {
                self.video.send(VCmd::SetTrack {
                    index: i,
                    gain: edit.0,
                    muted: edit.1,
                });
            }
        }
        if let Some(w) = &info.audio_warning {
            ui.colored_label(crate::theme::WARNING, w.render());
        } else if !info.audio_output.is_empty() {
            ui.colored_label(
                GREY,
                Msg::new("pl.output")
                    .text("name", video::output_name(&info.audio_output))
                    .render(),
            );
        }
        if let Some(n) = &info.audio_note {
            ui.colored_label(GREY, n.render());
        }
        if let Some(n) = &info.seek_notice {
            ui.colored_label(crate::theme::WARNING, n.render());
        }
    }

    /// The file facts, the original name and path, "show in Explorer" data and the game assignment of one clip.
    fn info_block(&mut self, ui: &mut egui::Ui, c: &ClipRow) {
        ui.add(egui::Label::new(egui::RichText::new(c.file_name.as_str()).strong()).truncate())
            .on_hover_text(c.file_name.as_str());
        // both columns together must fit: a wider grid pushes the clip grid over the panel
        let value_w = (ui.available_width() - 124.0).max(80.0);
        egui::Grid::new("details")
            .num_columns(2)
            .max_col_width(value_w)
            .show(ui, |ui| {
                let mut kv = |k: String, v: String| {
                    ui.colored_label(GREY, k);
                    // long values are cut at the panel edge (hover shows all) instead of widening the panel
                    ui.add(egui::Label::new(v.as_str()).truncate())
                        .on_hover_text(v.as_str());
                    ui.end_row();
                };
                kv(t("info.path"), clip_chars(&c.path, 70));
                kv(t("info.size"), size_text(c.size_bytes));
                kv(t("info.length"), dur_text(c.duration_ms));
                kv(
                    t("info.container"),
                    c.container.clone().unwrap_or_else(|| "—".into()),
                );
                kv(
                    t("info.video"),
                    format!(
                        "{} {}x{} @ {}",
                        c.video_codec.clone().unwrap_or_else(|| "—".into()),
                        c.width.unwrap_or(0),
                        c.height.unwrap_or(0),
                        c.fps_milli
                            .map_or("—".into(), |f| format!("{:.2}", f as f64 / 1000.0))
                    ),
                );
                kv(
                    t("info.audio"),
                    c.audio_tracks.map_or("—".into(), |n| n.to_string()),
                );
                kv(
                    t("info.recorded"),
                    c.recorded_ms.map_or(t("info.recorded.none"), date_text),
                );
                kv(
                    t("info.modified"),
                    c.modified_ms.map_or("—".into(), date_text),
                );
                kv(
                    t("info.game"),
                    c.game.clone().unwrap_or_else(|| t("info.game.none")),
                );
                kv(
                    t("info.state"),
                    t(match c.state {
                        ClipState::Available => "info.state.available",
                        ClipState::Missing => "info.state.missing",
                        ClipState::Unavailable => "info.state.unavailable",
                    }),
                );
                kv(
                    t("info.meta"),
                    format!(
                        "{}{}",
                        t(match c.meta_state {
                            MetaState::Pending => "info.meta.pending",
                            MetaState::Complete => "info.meta.complete",
                            MetaState::Partial => "info.meta.partial",
                            MetaState::Unsupported => "info.meta.unsupported",
                            MetaState::Damaged => "info.meta.damaged",
                            MetaState::Error => "info.meta.error",
                        }),
                        c.meta_error
                            .as_deref()
                            .map(|e| format!(" — {}", clip_chars(e, 50)))
                            .unwrap_or_default()
                    ),
                );
            });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("info.game.label"));
            ui.add(egui::TextEdit::singleline(&mut self.game_edit).desired_width(140.0));
            if ui.button(t("info.assign")).clicked() {
                let g =
                    (!self.game_edit.trim().is_empty()).then(|| self.game_edit.trim().to_string());
                self.lib.send(Cmd::SetClipGame(vec![c.id], g));
            }
        });
    }
}
