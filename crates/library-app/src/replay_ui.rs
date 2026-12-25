//! The "Instant Replay" section (Task 048, ADR 0076): the window that shows the state of Instant Replay and offers its controls, and the dispatcher of
//! the two replay hotkeys.
//!
//! * Everything shown comes from one [`ReplayStatus`] snapshot of the backend: capture active, source, available history, configured length, buffer
//!   usage, audio sources, saving state, why it is unavailable, the result of the previous save.
//! * The buttons and the hotkeys call the same [`ReplayController::command`]; a refused hotkey opens this window with the reason (it never fails silently).
//! * In this version the backend is [`NotReleasedBackend`]: the section says so and nothing is captured. A language change touches only the texts that are
//!   rendered each frame; it never reaches the backend, so it cannot restart capture.
//! * Settings (buffer length, length of "Save last X") are kept in `replay.txt`, written atomically; a file of a newer format is never overwritten.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use localization::{Msg, t};

use crate::hotkeys::HotkeyAction;
use crate::replay_model::{
    self as model, AudioSource, LoadProblem, LoadStatus, NotReleasedBackend, Origin, Outcome,
    ReplayBackend, ReplayCommand, ReplayController, ReplayState, ReplayStatus, SaveResult, Tone,
    Unavailable, fmt_bytes, fmt_clock,
};

/// One tick never advances the backend by more than this (a window that was hidden or the machine asleep must not make a burst of work).
const MAX_TICK: Duration = Duration::from_secs(5);

/// Sets the accessibility id of a widget (UI Automation `AutomationId`): stable, independent of the shown text and of the interface language.
fn a11y_id(ui: &egui::Ui, r: &egui::Response, id: &str) {
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_author_id(id.to_string()));
}

/// A length as a message (`45 s`, `5 min`): the unit is translated, the number is not.
pub fn length_msg(secs: u32) -> Msg {
    if secs >= 60 && secs.is_multiple_of(60) {
        Msg::new("rp.len.min").num("n", i64::from(secs / 60))
    } else {
        Msg::new("rp.len.s").num("n", i64::from(secs))
    }
}

fn tone_color(tone: Tone, ui: &egui::Ui) -> egui::Color32 {
    match tone {
        Tone::Ok => egui::Color32::from_rgb(110, 200, 120),
        Tone::Neutral => ui.visuals().weak_text_color(),
        Tone::Problem => egui::Color32::from_rgb(240, 170, 60),
    }
}

/// What the user did in the window this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    TurnOn,
    TurnOff,
    Save,
    History(u32),
    SaveLength(u32),
}

/// The window and the dispatcher.
#[derive(Debug)]
pub struct ReplayPanel {
    path: PathBuf,
    load: LoadStatus,
    /// A file of an unsupported format (or one that could not be read) is not overwritten implicitly.
    save_blocked: bool,
    save_error: Option<Msg>,
    ctl: ReplayController,
    open: bool,
    custom_history: u32,
    custom_save: u32,
    notice: Option<Msg>,
    length_problem: Option<Msg>,
    last_tick: Option<Instant>,
    log: Vec<(String, String)>,
}

impl ReplayPanel {
    /// Reads `<settings>/replay.txt`. The backend of this version is [`NotReleasedBackend`]; nothing is started here.
    pub fn new(settings_dir: &Path) -> Self {
        let (settings, _) = model::load(&settings_dir.join(model::FILE_NAME));
        Self::with_backend(
            settings_dir,
            Box::new(NotReleasedBackend::new(settings.history_s)),
        )
    }

    /// The panel on a given backend (the tests use the controlled synthetic backend).
    pub fn with_backend(settings_dir: &Path, backend: Box<dyn ReplayBackend>) -> Self {
        let path = settings_dir.join(model::FILE_NAME);
        let (settings, load) = model::load(&path);
        let save_blocked = matches!(
            load,
            LoadStatus::Problem(LoadProblem::Unsupported(_) | LoadProblem::Unreadable(_))
        );
        ReplayPanel {
            path,
            load,
            save_blocked,
            save_error: None,
            ctl: ReplayController::new(backend, settings),
            open: false,
            custom_history: settings.history_s,
            custom_save: settings.save_s,
            notice: None,
            length_problem: None,
            last_tick: None,
            log: Vec::new(),
        }
    }

    /// True when the folder must not be added to the library (it overlaps the private buffer of a running session; L-324).
    pub fn folder_conflict(&self, folder: &std::path::Path) -> bool {
        self.ctl.folder_conflict(folder)
    }

    /// Task 055: the Start screen opens the details window (never closes it).
    pub fn open_details(&mut self) {
        if !self.open {
            self.toggle();
        }
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        let open = self.open;
        self.log
            .push(("replay-panel".to_string(), format!("\"open\":{open}")));
    }

    /// Event-log lines for the application's event log.
    pub fn take_log(&mut self) -> Vec<(String, String)> {
        let mut out = std::mem::take(&mut self.log);
        out.extend(self.ctl.take_log());
        out
    }

    /// One tick (called from `App::logic`, also while the window is hidden): moves the backend forward by the time that has passed.
    pub fn tick(&mut self, now: Instant) {
        let elapsed = self
            .last_tick
            .map_or(Duration::ZERO, |t| now.saturating_duration_since(t))
            .min(MAX_TICK);
        self.last_tick = Some(now);
        self.ctl.tick(elapsed);
    }

    /// The single entry of every command of the section (buttons and hotkeys). A refused hotkey opens the window: the reason must be visible.
    pub fn command(&mut self, cmd: ReplayCommand, origin: Origin, now: Instant) -> Outcome {
        let o = self.ctl.command(cmd, origin, now);
        if origin == Origin::Hotkey && matches!(o, Outcome::Refused(_)) && !self.open {
            self.toggle();
        }
        o
    }

    /// A trigger of a global hotkey. Only the two replay actions are handled here (`None` for any other).
    pub fn on_hotkey(&mut self, action: HotkeyAction, now: Instant) -> Option<Outcome> {
        let cmd = match action {
            HotkeyAction::ToggleReplay => ReplayCommand::Toggle,
            HotkeyAction::SaveReplay => ReplayCommand::SaveLast(self.ctl.settings().save_s),
            HotkeyAction::ToggleRecording | HotkeyAction::ToggleMicMute => return None,
        };
        Some(self.command(cmd, Origin::Hotkey, now))
    }

    fn persist(&mut self) {
        if self.save_blocked {
            self.save_error = Some(Msg::new("rp.settings.save-blocked"));
            return;
        }
        match model::save(&self.path, &self.ctl.settings()) {
            Ok(()) => self.save_error = None,
            Err(e) => {
                self.save_error =
                    Some(Msg::new("rp.settings.save-failed").text("detail", e.kind().to_string()));
            }
        }
    }

    /// Task 055: the status and the settings for the Start screen (one snapshot; nothing is started by reading it).
    pub fn snapshot(&self) -> (ReplayStatus, model::ReplaySettings) {
        (self.ctl.status(), self.ctl.settings())
    }

    /// Task 055: the history lengths the Start screen offers now (the same list and rules as the details window).
    pub fn history_choices(&self) -> Vec<u32> {
        let st = self.ctl.status();
        let tracks = u32::try_from(st.audio.len()).unwrap_or(u32::MAX).max(3);
        model::history_choices(tracks, st.free_disk_bytes)
            .into_iter()
            .filter(|(_, ok)| *ok)
            .map(|(s, _)| s)
            .collect()
    }

    /// Task 056: the offered lengths of the saved clip (not longer than the history), for the dial menu of the Start screen.
    pub fn save_choices(&self) -> Vec<u32> {
        model::save_choices(self.ctl.settings().history_s)
            .into_iter()
            .filter(|(_, ok)| *ok)
            .map(|(s, _)| s)
            .collect()
    }

    /// Task 055: the same commands as the buttons of the details window (the Start screen has no logic of its own).
    pub fn start_act(&mut self, act: &crate::start_ui::StartAct) {
        use crate::start_ui::StartAct as S;
        match act {
            S::TurnOn => self.apply(Act::TurnOn),
            S::TurnOff => self.apply(Act::TurnOff),
            S::Save => self.apply(Act::Save),
            S::SetHistory(s) => self.apply(Act::History(*s)),
            S::SetSave(s) => self.apply(Act::SaveLength(*s)),
            _ => {}
        }
    }

    fn apply(&mut self, act: Act) {
        let now = Instant::now();
        match act {
            Act::TurnOn => {
                self.command(ReplayCommand::Enable, Origin::Button, now);
            }
            Act::TurnOff => {
                self.command(ReplayCommand::Disable, Origin::Button, now);
            }
            Act::Save => {
                let secs = self.ctl.settings().save_s;
                self.command(ReplayCommand::SaveLast(secs), Origin::Button, now);
            }
            Act::History(secs) => {
                self.length_problem = None;
                match self.ctl.set_history_s(secs) {
                    Ok(clamped) => {
                        self.notice = clamped.then(|| {
                            Msg::new("rp.notice.save-clamped")
                                .sub("length", length_msg(self.ctl.settings().save_s))
                        });
                        self.custom_history = secs;
                        self.persist();
                    }
                    Err(p) => self.length_problem = Some(p.msg()),
                }
            }
            Act::SaveLength(secs) => {
                self.length_problem = None;
                self.notice = None;
                match self.ctl.set_save_s(secs) {
                    Ok(()) => {
                        self.custom_save = secs;
                        self.persist();
                    }
                    Err(p) => self.length_problem = Some(p.msg()),
                }
            }
        }
    }

    fn load_notice(&self) -> Option<(Msg, &'static str)> {
        match &self.load {
            LoadStatus::Problem(LoadProblem::Damaged(_)) => {
                Some((Msg::new("rp.load.damaged"), "mf.rp.load.damaged"))
            }
            LoadStatus::Problem(LoadProblem::Unsupported(_)) => {
                Some((Msg::new("rp.load.unsupported"), "mf.rp.load.unsupported"))
            }
            LoadStatus::Problem(LoadProblem::Unreadable(_)) => {
                Some((Msg::new("rp.load.unreadable"), "mf.rp.load.unreadable"))
            }
            LoadStatus::Loaded | LoadStatus::Missing => None,
        }
    }

    /// Draws the window (when open).
    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let mut open = true;
        let mut acts: Vec<Act> = Vec::new();
        // the id does not come from the (translated) title: a language switch keeps the window, its position and size
        egui::Window::new(t("rp.title"))
            .id(egui::Id::unique("mf.rp.window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(520.0)
            // 057: centred (not at a corner) and never taller than the room under the navigation bar
            .constrain_to(crate::start_ui::below_nav(ctx))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .max_height((crate::start_ui::below_nav(ctx).height() - 44.0).max(200.0))
            .vscroll(true)
            .show(ctx, |ui| acts = self.body(ui));
        // the state changes by itself while capturing: look again in a second
        if self.ctl.status().state.capturing() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        for a in acts {
            self.apply(a);
        }
        if !open {
            self.toggle();
        }
    }

    fn body(&mut self, ui: &mut egui::Ui) -> Vec<Act> {
        let mut acts = Vec::new();
        let st = self.ctl.status();
        if let Some((m, id)) = self.load_notice() {
            let r = ui.colored_label(egui::Color32::from_rgb(240, 170, 60), m.render());
            a11y_id(ui, &r, id);
        }
        let r = ui.label(
            egui::RichText::new(st.state.msg().render())
                .heading()
                .color(tone_color(st.state.tone(), ui)),
        );
        a11y_id(ui, &r, "mf.rp.state");
        if let Some(u) = st.unavailable {
            let r = ui.colored_label(
                egui::Color32::from_rgb(240, 170, 60),
                Msg::new("rp.reason").sub("why", u.msg()).render(),
            );
            a11y_id(ui, &r, "mf.rp.reason");
        }
        ui.separator();
        self.status_grid(ui, &st);
        ui.separator();
        self.controls(ui, &st, &mut acts);
        ui.separator();
        ui.small(t("rp.hotkeys.note"));
        acts
    }

    fn status_grid(&self, ui: &mut egui::Ui, st: &ReplayStatus) {
        let yes_no = |b: bool| t(if b { "rp.val.yes" } else { "rp.val.no" });
        egui::Grid::new("replay-grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                row(
                    ui,
                    "rp.row.capture",
                    yes_no(st.state.capturing()),
                    "mf.rp.capture",
                );
                row(
                    ui,
                    "rp.row.source",
                    st.source.clone().unwrap_or_else(|| t("common.none")),
                    "mf.rp.source",
                );
                row(
                    ui,
                    "rp.row.history",
                    Msg::new("rp.val.history")
                        .text("available", fmt_clock(st.available_ms))
                        .text("configured", fmt_clock(st.configured_ms))
                        .render(),
                    "mf.rp.history",
                );
                ui.label(t("rp.row.buffer"));
                ui.vertical(|ui| {
                    let frac = if st.buffer_limit_bytes == 0 {
                        0.0
                    } else {
                        (st.buffer_bytes as f64 / st.buffer_limit_bytes as f64).clamp(0.0, 1.0)
                    };
                    let text = Msg::new("rp.val.buffer")
                        .text("used", fmt_bytes(st.buffer_bytes))
                        .text("limit", fmt_bytes(st.buffer_limit_bytes))
                        .render();
                    let r = ui.add(
                        egui::ProgressBar::new(frac as f32)
                            .desired_width(240.0)
                            .text(text),
                    );
                    a11y_id(ui, &r, "mf.rp.buffer");
                });
                ui.end_row();
                ui.label(t("rp.row.audio"));
                ui.vertical(|ui| {
                    if st.audio.is_empty() {
                        let r = ui.label(t("common.none"));
                        a11y_id(ui, &r, "mf.rp.audio.none");
                    }
                    for (i, a) in st.audio.iter().enumerate() {
                        let r = ui.label(audio_text(a));
                        a11y_id(ui, &r, &format!("mf.rp.audio.{i}"));
                    }
                });
                ui.end_row();
                row(
                    ui,
                    "rp.row.saving",
                    if st.saves_running == 0 {
                        t("rp.val.saving-none")
                    } else {
                        Msg::new("rp.val.saving")
                            .num("n", i64::from(st.saves_running))
                            .render()
                    },
                    "mf.rp.saving",
                );
                row(
                    ui,
                    "rp.row.last-save",
                    last_save_text(st).render(),
                    "mf.rp.last-save",
                );
                // several clips in a row: one short line with the tally (no notification, no percentage); a single save is already said by the row above
                if st.recent_saves.len() > 1 {
                    row(
                        ui,
                        "rp.row.recent-saves",
                        recent_saves_text(st).render(),
                        "mf.rp.recent-saves",
                    );
                }
            });
    }

    fn controls(&mut self, ui: &mut egui::Ui, st: &ReplayStatus, acts: &mut Vec<Act>) {
        let released = st.unavailable != Some(Unavailable::NotReleased);
        let settings = self.ctl.settings();
        ui.horizontal(|ui| {
            let on = st.state != ReplayState::Disabled;
            let (label, hint, act) = if on {
                (t("rp.btn.off"), t("rp.btn.off.hint"), Act::TurnOff)
            } else {
                (t("rp.btn.on"), t("rp.btn.on.hint"), Act::TurnOn)
            };
            let r = ui
                .add_enabled(
                    released && st.state != ReplayState::Stopping,
                    egui::Button::new(label),
                )
                .on_hover_text(hint)
                .on_disabled_hover_text(t("rp.disabled.hint"));
            a11y_id(ui, &r, "mf.rp.toggle");
            if r.clicked() {
                acts.push(act);
            }
            let r = ui
                .add_enabled(
                    released,
                    egui::Button::new(
                        Msg::new("rp.btn.save")
                            .sub("length", length_msg(settings.save_s))
                            .render(),
                    ),
                )
                .on_hover_text(t("rp.btn.save.hint"))
                .on_disabled_hover_text(t("rp.disabled.hint"));
            a11y_id(ui, &r, "mf.rp.save");
            if r.clicked() {
                acts.push(Act::Save);
            }
        });
        if let Some((origin, why)) = self.ctl.last_refusal() {
            let origin = Msg::new(match origin {
                Origin::Button => "rp.origin.button",
                Origin::Hotkey => "rp.origin.hotkey",
            });
            let r = ui.colored_label(
                egui::Color32::from_rgb(240, 170, 60),
                Msg::new("rp.refusal")
                    .sub("origin", origin)
                    .sub("why", why.msg())
                    .render(),
            );
            a11y_id(ui, &r, "mf.rp.refusal");
        }
        ui.add_enabled_ui(released, |ui| {
            let tracks = u32::try_from(
                st.audio
                    .iter()
                    .filter(|a| a.state != model::AudioState::Off)
                    .count(),
            )
            .unwrap_or(u32::MAX);
            ui.horizontal(|ui| {
                ui.label(t("rp.label.history"));
                let choices = model::history_choices(tracks, st.free_disk_bytes);
                if let Some(v) =
                    length_combo(ui, "mf.rp.history-select", settings.history_s, &choices)
                {
                    acts.push(Act::History(v));
                }
                ui.label(t("rp.label.custom"));
                let r = ui.add(
                    egui::DragValue::new(&mut self.custom_history)
                        .range(model::MIN_HISTORY_S..=model::MAX_HISTORY_S)
                        .suffix(" s"),
                );
                a11y_id(ui, &r, "mf.rp.custom-history");
                let r = ui.button(t("rp.label.apply"));
                a11y_id(ui, &r, "mf.rp.custom-history-apply");
                if r.clicked() {
                    acts.push(Act::History(self.custom_history));
                }
            });
            ui.horizontal(|ui| {
                ui.label(t("rp.label.save"));
                let choices = model::save_choices(settings.history_s);
                if let Some(v) = length_combo(ui, "mf.rp.save-select", settings.save_s, &choices) {
                    acts.push(Act::SaveLength(v));
                }
                ui.label(t("rp.label.custom"));
                let r = ui.add(
                    egui::DragValue::new(&mut self.custom_save)
                        .range(model::MIN_HISTORY_S..=settings.history_s)
                        .suffix(" s"),
                );
                a11y_id(ui, &r, "mf.rp.custom-save");
                let r = ui.button(t("rp.label.apply"));
                a11y_id(ui, &r, "mf.rp.custom-save-apply");
                if r.clicked() {
                    acts.push(Act::SaveLength(self.custom_save));
                }
            });
        });
        if let Some(p) = &self.length_problem {
            let r = ui.colored_label(egui::Color32::from_rgb(240, 170, 60), p.render());
            a11y_id(ui, &r, "mf.rp.length-problem");
        }
        if let Some(n) = &self.notice {
            let r = ui.colored_label(egui::Color32::from_rgb(240, 170, 60), n.render());
            a11y_id(ui, &r, "mf.rp.notice");
        }
        if let Some(e) = &self.save_error {
            ui.colored_label(egui::Color32::LIGHT_RED, e.render());
        }
    }
}

fn row(ui: &mut egui::Ui, key: &'static str, value: String, id: &str) {
    ui.label(t(key));
    let r = ui.label(value);
    a11y_id(ui, &r, id);
    ui.end_row();
}

fn audio_text(a: &AudioSource) -> String {
    Msg::new("rp.val.audio-item")
        .text("label", a.label.clone())
        .sub("state", a.state.msg())
        .render()
}

/// The result of the previous save as a message (a shorter clip is said to be shorter, never presented as the full length).
pub fn last_save_text(st: &ReplayStatus) -> Msg {
    let Some(rep) = st.last_save else {
        return Msg::new("rp.save.none");
    };
    match rep.outcome {
        SaveResult::Completed { complete: true } => {
            Msg::new("rp.save.completed").text("actual", fmt_clock(rep.actual_ms))
        }
        SaveResult::Completed { complete: false } => Msg::new("rp.save.completed-short")
            .text("actual", fmt_clock(rep.actual_ms))
            .text("requested", fmt_clock(rep.requested_ms)),
        SaveResult::Cancelled => Msg::new("rp.save.cancelled"),
        SaveResult::Failed(code) => Msg::new("rp.save.failed").text("code", code),
    }
}

/// The tally of the recent saves: how many became a clip, how many failed (and why), how many were cancelled. Never a percentage: there is no honest progress.
pub fn recent_saves_text(st: &ReplayStatus) -> Msg {
    let (mut ok, mut failed, mut cancelled) = (0u32, 0u32, 0u32);
    let mut codes: Vec<&'static str> = Vec::new();
    for e in &st.recent_saves {
        match e.report.outcome {
            SaveResult::Completed { .. } => ok += 1,
            SaveResult::Cancelled => cancelled += 1,
            SaveResult::Failed(code) => {
                failed += 1;
                if !codes.contains(&code) {
                    codes.push(code);
                }
            }
        }
    }
    let key = if failed > 0 {
        "rp.val.recent-failed"
    } else {
        "rp.val.recent"
    };
    Msg::new(key)
        .text("ok", ok.to_string())
        .text("failed", failed.to_string())
        .text("cancelled", cancelled.to_string())
        .text("codes", codes.join(", "))
}

/// A list of lengths; values that cannot be offered now are shown but cannot be chosen. Returns the newly chosen value.
fn length_combo(ui: &mut egui::Ui, id: &str, current: u32, choices: &[(u32, bool)]) -> Option<u32> {
    let mut picked = current;
    let r = egui::ComboBox::from_id_salt(id)
        .selected_text(length_msg(current).render())
        .show_ui(ui, |ui| {
            for &(secs, offered) in choices {
                ui.add_enabled_ui(offered, |ui| {
                    ui.selectable_value(&mut picked, secs, length_msg(secs).render());
                });
            }
        });
    a11y_id(ui, &r.response, id);
    (picked != current).then_some(picked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    use localization::Lang;

    use crate::replay_model::{Refusal, ReplaySettings};
    use crate::replay_synth::{SharedBackend, SyntheticBackend};

    const SEC: Duration = Duration::from_secs(1);

    fn dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("mf-replay-ui-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        d
    }

    /// One frame with the accessibility tree: the (author id, shown text) of every node that has an id.
    fn frame_ids(ctx: &egui::Context, p: &mut ReplayPanel) -> Vec<(String, String)> {
        ctx.enable_accesskit();
        let mut found = Vec::new();
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| p.show(ui.ctx()));
            output.textures_delta.clear();
            if let Some(u) = output.platform_output.accesskit_update {
                found = u
                    .nodes
                    .iter()
                    .filter_map(|(_, n)| {
                        let id = n.author_id()?.to_string();
                        let text = n
                            .label()
                            .or_else(|| n.value())
                            .unwrap_or_default()
                            .to_string();
                        Some((id, text))
                    })
                    .collect();
            }
        }
        found
    }

    fn text_of(ids: &[(String, String)], id: &str) -> Option<String> {
        ids.iter().find(|(i, _)| i == id).map(|(_, t)| t.clone())
    }

    struct Synth {
        p: ReplayPanel,
        h: Rc<RefCell<SyntheticBackend>>,
        t: Instant,
    }

    impl Synth {
        fn new(name: &str, history_s: u32) -> Synth {
            let h = Rc::new(RefCell::new(SyntheticBackend::new(history_s)));
            let d = dir(name);
            std::fs::write(
                d.join(model::FILE_NAME),
                ReplaySettings {
                    history_s,
                    save_s: history_s.min(60),
                }
                .encode(),
            )
            .expect("settings");
            let p = ReplayPanel::with_backend(&d, Box::new(SharedBackend(h.clone())));
            Synth {
                p,
                h,
                t: Instant::now(),
            }
        }

        fn wait(&mut self, secs: u32) {
            for _ in 0..secs {
                self.t += SEC;
                self.p.tick(self.t);
            }
        }

        fn state(&self) -> ReplayState {
            self.p.ctl.status().state
        }
    }

    #[test]
    fn the_production_section_says_it_is_unavailable_and_nothing_starts() {
        let d = dir("production");
        let mut p = ReplayPanel::new(&d);
        p.toggle();
        let ctx = egui::Context::default();
        let ids = frame_ids(&ctx, &mut p);
        for id in [
            "mf.rp.state",
            "mf.rp.reason",
            "mf.rp.capture",
            "mf.rp.source",
            "mf.rp.history",
            "mf.rp.buffer",
            "mf.rp.audio.none",
            "mf.rp.saving",
            "mf.rp.last-save",
            "mf.rp.toggle",
            "mf.rp.save",
            "mf.rp.history-select",
            "mf.rp.save-select",
        ] {
            assert!(ids.iter().any(|(i, _)| i == id), "missing {id}: {ids:?}");
        }
        assert_eq!(
            text_of(&ids, "mf.rp.state").as_deref(),
            Some(ReplayState::Disabled.msg().render().as_str())
        );
        assert!(
            text_of(&ids, "mf.rp.reason")
                .unwrap_or_default()
                .contains(&Unavailable::NotReleased.msg().render()),
            "the reason is shown"
        );
        // the hotkeys are refused with the same reason, and a refused hotkey opens the window
        p.toggle();
        assert!(!p.open);
        let now = Instant::now();
        assert_eq!(
            p.on_hotkey(HotkeyAction::ToggleReplay, now),
            Some(Outcome::Refused(Refusal::NotReleased))
        );
        assert!(p.open, "a refused hotkey shows the reason");
        assert_eq!(
            p.on_hotkey(HotkeyAction::SaveReplay, now + 2 * SEC),
            Some(Outcome::Refused(Refusal::NotReleased))
        );
        assert_eq!(p.on_hotkey(HotkeyAction::ToggleRecording, now), None);
        assert_eq!(p.on_hotkey(HotkeyAction::ToggleMicMute, now), None);
        // a click on "turn on" goes through the same contract
        p.apply(Act::TurnOn);
        assert_eq!(
            p.ctl.last_refusal(),
            Some((Origin::Button, Refusal::NotReleased))
        );
        let ids = frame_ids(&ctx, &mut p);
        assert!(text_of(&ids, "mf.rp.refusal").is_some());
        assert_eq!(p.ctl.status().state, ReplayState::Disabled);
        // looking at the section writes nothing
        assert!(!d.join(model::FILE_NAME).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn every_state_is_shown_with_stable_ids_in_both_languages() {
        let base = [
            "mf.rp.state",
            "mf.rp.capture",
            "mf.rp.source",
            "mf.rp.history",
            "mf.rp.buffer",
            "mf.rp.saving",
            "mf.rp.last-save",
            "mf.rp.toggle",
            "mf.rp.save",
            "mf.rp.audio.0",
            "mf.rp.audio.1",
        ];
        let mut shown = std::collections::HashSet::new();
        for lang in [Lang::EN, Lang::PL] {
            localization::set_current(lang);
            for target in ReplayState::ALL {
                let mut s = Synth::new(&format!("states-{}-{}", lang.tag(), target.key()), 60);
                s.h.borrow_mut().choose_source("Test window");
                s.h.borrow_mut().set_audio(&[
                    ("Game", model::AudioState::Active),
                    ("Messenger", model::AudioState::Lost),
                ]);
                reach(&mut s, target);
                assert_eq!(s.state(), target, "setup for {}", target.key());
                s.p.open = true;
                let ctx = egui::Context::default();
                let ids = frame_ids(&ctx, &mut s.p);
                for id in base {
                    assert!(
                        ids.iter().any(|(i, _)| i == id),
                        "{lang:?} {target:?} missing {id}"
                    );
                }
                let shown_state = text_of(&ids, "mf.rp.state").expect("state label");
                assert_eq!(shown_state, target.msg().render_in(lang), "{lang:?}");
                shown.insert((lang.tag(), shown_state));
                if target.tone() == Tone::Problem {
                    assert!(
                        text_of(&ids, "mf.rp.reason").is_some(),
                        "a problem state says why: {target:?}"
                    );
                }
                let _ = std::fs::remove_dir_all(dir(&format!(
                    "states-{}-{}",
                    lang.tag(),
                    target.key()
                )));
            }
        }
        localization::set_current(Lang::EN);
        assert_eq!(
            shown.len(),
            18,
            "nine different texts in each of two languages"
        );
    }

    /// Drives the synthetic backend through the panel into `target`.
    fn reach(s: &mut Synth, target: ReplayState) {
        let now = s.t;
        match target {
            ReplayState::Disabled => {}
            ReplayState::Preparing => {
                s.p.command(ReplayCommand::Enable, Origin::Button, now);
            }
            ReplayState::Buffering => {
                s.p.command(ReplayCommand::Enable, Origin::Button, now);
                // the first tick only sets the clock
                s.wait(2);
            }
            ReplayState::HistoryAvailable => {
                s.p.command(ReplayCommand::Enable, Origin::Button, now);
                s.wait(8);
            }
            ReplayState::SavingClip => {
                s.p.command(ReplayCommand::Enable, Origin::Button, now);
                s.wait(8);
                s.p.command(ReplayCommand::SaveLast(15), Origin::Button, s.t);
            }
            ReplayState::SourceLost => {
                s.p.command(ReplayCommand::Enable, Origin::Button, now);
                s.wait(8);
                s.h.borrow_mut().lose_source();
            }
            ReplayState::StorageFull => {
                s.p.command(ReplayCommand::Enable, Origin::Button, now);
                s.wait(8);
                s.h.borrow_mut().fill_storage();
            }
            ReplayState::Error => {
                s.p.command(ReplayCommand::Enable, Origin::Button, now);
                s.wait(8);
                s.h.borrow_mut().inject_fault("encoder");
            }
            ReplayState::Stopping => {
                s.p.command(ReplayCommand::Enable, Origin::Button, now);
                s.wait(8);
                s.p.command(ReplayCommand::SaveLast(15), Origin::Button, s.t);
                s.p.command(ReplayCommand::Disable, Origin::Button, s.t);
            }
        }
    }

    #[test]
    fn a_language_change_or_a_redraw_never_restarts_capture() {
        let mut s = Synth::new("language", 60);
        s.h.borrow_mut().choose_source("Test window");
        reach(&mut s, ReplayState::HistoryAvailable);
        s.p.open = true;
        let before = s.p.ctl.status();
        assert_eq!(s.h.borrow().sessions_started, 1);
        let ctx = egui::Context::default();
        for lang in [Lang::PL, Lang::EN, Lang::PL, Lang::EN] {
            localization::set_current(lang);
            frame_ids(&ctx, &mut s.p);
        }
        assert_eq!(s.h.borrow().sessions_started, 1, "no new capture session");
        assert_eq!(s.p.ctl.status(), before, "the state did not move");
        assert_eq!(s.state(), ReplayState::HistoryAvailable);
        localization::set_current(Lang::EN);
        let _ = std::fs::remove_dir_all(dir("language"));
    }

    #[test]
    fn the_button_and_the_hotkey_share_one_contract_through_the_panel() {
        let mut s = Synth::new("contract", 120);
        s.p.open = true;
        let ctx = egui::Context::default();
        // no source chosen: the button refuses (nothing is chosen automatically) and says why
        s.p.apply(Act::TurnOn);
        assert_eq!(
            s.p.ctl.last_refusal(),
            Some((Origin::Button, Refusal::NoSource))
        );
        let ids = frame_ids(&ctx, &mut s.p);
        let shown = text_of(&ids, "mf.rp.refusal").expect("refusal shown");
        assert!(shown.contains(&Refusal::NoSource.msg().render()), "{shown}");
        // the same command from the hotkey: the same refusal
        let o = s.p.on_hotkey(HotkeyAction::ToggleReplay, s.t + 2 * SEC);
        assert_eq!(o, Some(Outcome::Refused(Refusal::NoSource)));
        // source chosen: the hotkey switches on; saving needs material, then uses the configured "Save last" length
        s.h.borrow_mut().choose_source("Test window");
        let o = s.p.on_hotkey(HotkeyAction::ToggleReplay, s.t + 4 * SEC);
        assert_eq!(o, Some(Outcome::Enabled));
        s.t += 4 * SEC;
        let o = s.p.on_hotkey(HotkeyAction::SaveReplay, s.t + 2 * SEC);
        assert_eq!(o, Some(Outcome::Refused(Refusal::Preparing)));
        s.t += 2 * SEC;
        s.wait(32);
        assert_eq!(s.p.ctl.settings().save_s, 60);
        s.p.apply(Act::SaveLength(30));
        let o = s.p.on_hotkey(HotkeyAction::SaveReplay, s.t + 2 * SEC);
        assert!(
            matches!(
                o,
                Some(Outcome::SaveAccepted {
                    requested_ms: 30_000,
                    ..
                })
            ),
            "the hotkey saves the configured length: {o:?}"
        );
        let log = s.p.take_log();
        assert!(log.iter().any(|(k, f)| k == "replay-command"
            && f.contains("\"origin\":\"hotkey\"")
            && f.contains("\"secs\":30")));
        assert!(log.iter().all(|(_, f)| !f.contains("Test window")));
        let _ = std::fs::remove_dir_all(dir("contract"));
    }

    #[test]
    fn settings_are_written_atomically_a_newer_file_is_kept_and_a_damaged_one_is_replaced() {
        let d = dir("settings");
        let f = d.join(model::FILE_NAME);
        let mut p = ReplayPanel::new(&d);
        assert_eq!(p.ctl.settings(), ReplaySettings::default());
        // a change is validated, applied and saved; "Save last" follows the history when it would be longer
        p.apply(Act::History(1800));
        p.apply(Act::SaveLength(900));
        assert_eq!(
            model::load(&f),
            (
                ReplaySettings {
                    history_s: 1800,
                    save_s: 900
                },
                LoadStatus::Loaded
            )
        );
        p.apply(Act::History(120));
        assert_eq!(
            p.ctl.settings(),
            ReplaySettings {
                history_s: 120,
                save_s: 120
            }
        );
        assert!(
            p.notice.is_some(),
            "the user is told the length was lowered"
        );
        // a value outside the range is refused with the reason and changes nothing
        p.apply(Act::History(5));
        assert!(p.length_problem.is_some());
        assert_eq!(p.ctl.settings().history_s, 120);
        assert_eq!(model::load(&f).0.history_s, 120);
        p.apply(Act::SaveLength(600));
        assert_eq!(
            p.ctl.settings().save_s,
            120,
            "longer than the buffer: refused"
        );
        // a file of a newer format is never overwritten
        let newer = "format=9\nhistory_s=300\nsave_s=300\n";
        std::fs::write(&f, newer).expect("w");
        let mut p = ReplayPanel::new(&d);
        assert!(p.save_blocked);
        assert_eq!(p.ctl.settings(), ReplaySettings::default());
        p.apply(Act::History(600));
        assert_eq!(std::fs::read_to_string(&f).expect("r"), newer);
        assert!(p.save_error.is_some());
        let ctx = egui::Context::default();
        p.open = true;
        let ids = frame_ids(&ctx, &mut p);
        assert!(ids.iter().any(|(i, _)| i == "mf.rp.load.unsupported"));
        // a damaged file gives the defaults and is replaced by the next deliberate change
        std::fs::write(&f, "history_s=banana\n").expect("w");
        let mut p = ReplayPanel::new(&d);
        assert!(!p.save_blocked);
        assert_eq!(p.ctl.settings(), ReplaySettings::default());
        p.apply(Act::History(600));
        assert_eq!(model::load(&f).1, LoadStatus::Loaded);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_last_save_is_said_plainly_a_shorter_clip_is_never_shown_as_full() {
        let mut st = ReplayStatus::disabled(300, None);
        assert_eq!(last_save_text(&st).key, "rp.save.none");
        st.last_save = Some(model::SaveReport {
            requested_ms: 300_000,
            actual_ms: 300_000,
            outcome: SaveResult::Completed { complete: true },
        });
        assert_eq!(last_save_text(&st).key, "rp.save.completed");
        st.last_save = Some(model::SaveReport {
            requested_ms: 300_000,
            actual_ms: 40_000,
            outcome: SaveResult::Completed { complete: false },
        });
        let m = last_save_text(&st);
        assert_eq!(m.key, "rp.save.completed-short");
        let text = m.render_in(Lang::EN);
        assert!(
            text.contains("0:40") && text.contains("5:00") && text.contains("SHORTER"),
            "{text}"
        );
        let text = m.render_in(Lang::PL);
        assert!(
            text.contains("0:40") && text.contains("5:00") && text.contains("KRÓTSZY"),
            "{text}"
        );
        st.last_save = Some(model::SaveReport {
            requested_ms: 1,
            actual_ms: 0,
            outcome: SaveResult::Cancelled,
        });
        assert_eq!(last_save_text(&st).key, "rp.save.cancelled");
        st.last_save = Some(model::SaveReport {
            requested_ms: 1,
            actual_ms: 0,
            outcome: SaveResult::Failed("copy-error"),
        });
        assert_eq!(last_save_text(&st).key, "rp.save.failed");
    }

    /// Every key the section uses exists in both languages (a missing key would show the English fallback or the key itself), and every `rp.` key of
    /// the catalog is used (no orphans).
    #[test]
    fn every_text_of_the_section_exists_in_both_languages_and_none_is_unused() {
        let sources = [
            include_str!("replay_model.rs"),
            include_str!("replay_ui.rs"),
            include_str!("hotkeys.rs"),
            include_str!(concat!("ap", "p.rs")),
        ];
        let mut used = std::collections::BTreeSet::new();
        for src in sources {
            let mut rest = src;
            while let Some(i) = rest.find("\"rp.") {
                let tail = &rest[i + 1..];
                let end = tail.find('"').expect("closing quote");
                let key = &tail[..end];
                // the prefix literals of this test itself end with a dot and are not keys
                if !key.ends_with('.')
                    && key.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-'
                    })
                {
                    used.insert(key.to_string());
                }
                rest = &tail[end..];
            }
        }
        assert!(used.len() > 70, "the scan found {} keys", used.len());
        let tr = localization::translations();
        for key in &used {
            for lang in [Lang::EN, Lang::PL] {
                assert!(tr.has_own(lang, key), "{lang:?} lacks {key}");
            }
        }
        for key in [
            "nav.replay",
            "nav.replay.hint",
            "hk.action.save-replay",
            "hk.action.toggle-replay",
        ] {
            for lang in [Lang::EN, Lang::PL] {
                assert!(tr.has_own(lang, key), "{lang:?} lacks {key}");
            }
        }
        // orphans: every `rp.` key of the English catalog is used by the code (plural variants are checked by their base key)
        let en = include_str!("../../localization/locales/en.lang");
        for line in en.lines() {
            let Some((k, _)) = line.split_once(" = ") else {
                continue;
            };
            if !k.starts_with("rp.") {
                continue;
            }
            let base = k.split('[').next().unwrap_or(k);
            assert!(used.contains(base), "unused text: {base}");
        }
    }

    // -----------------------------------------------------------------------------------------------------------------------------------------------
    // Task 051: the panel and the controller on top of the REAL engine (real FFmpeg/NVENC, synthetic generator, own test library). Not part of the
    // distributed build: `#[ignore]`, run by scripts/test-replay-engine.ps1. Hotkey events come from a separate thread through a channel (a driver
    // test of the event path, NOT a physical keypress; no system hotkey is registered).
    // -----------------------------------------------------------------------------------------------------------------------------------------------

    fn ffmpeg_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tools")
            .join("ffmpeg-lgpl")
            .join("n8.1")
            .join("ffmpeg-n8.1-latest-win64-lgpl-shared-8.1")
            .join("bin")
    }

    fn real_work(tag: &str) -> PathBuf {
        crate::test_evidence::fresh_dir(tag)
    }

    fn real_backend(w: &Path, history_s: u32) -> (crate::replay_backend::EngineBackend, PathBuf) {
        use crate::replay_backend::{EngineBackend, EngineSettings, ProviderFactory};
        let library = w.join("Library");
        let clips = library.join("Clips");
        std::fs::create_dir_all(&clips).expect("clips");
        let settings = EngineSettings {
            ffmpeg: crate::test_evidence::gated_bins(&crate::test_evidence::task(), &ffmpeg_dir())
                .0,
            ffprobe: crate::test_evidence::gated_bins(&crate::test_evidence::task(), &ffmpeg_dir())
                .1,
            buffer_root: w.join("buffer"),
            clips_dir: clips.clone(),
            library_roots: vec![library],
            width: 640,
            height: 360,
            fps: 60,
            tracks: vec!["game".into(), "messenger".into(), "microphone".into()],
            video_kbps: 4000,
            call_log: Some(w.join("calls.log")),
        };
        let factory: ProviderFactory = Box::new(|| {
            let (p, _c) = replay_engine::synth::SynthProvider::new(
                640,
                360,
                60,
                3,
                Some(60 * 120),
                Duration::from_millis(1200),
                7,
            );
            Ok(Box::new(p) as Box<dyn replay_engine::MediaProvider>)
        });
        let mut b = EngineBackend::new(settings, factory, history_s);
        b.set_source_label("Own test window");
        (b, clips)
    }

    #[test]
    #[ignore = "real FFmpeg/NVENC for ~2.5 minutes; scripts/test-replay-engine.ps1"]
    fn the_panel_runs_the_real_engine_in_both_languages_through_language_changes_hidden_frames_and_a_restart()
     {
        use std::sync::mpsc;
        for lang in [Lang::PL, Lang::EN] {
            localization::set_current(lang);
            let w = real_work(&format!("panel-{}", lang.tag()));
            let sd = w.join("settings");
            std::fs::create_dir_all(&sd).expect("settings dir");
            std::fs::write(
                sd.join(model::FILE_NAME),
                ReplaySettings {
                    history_s: 30,
                    save_s: 15,
                }
                .encode(),
            )
            .expect("settings");
            let (backend, clips) = real_backend(&w, 30);
            let mut p = ReplayPanel::with_backend(&sd, Box::new(backend));
            p.open = true;
            let ctx = egui::Context::default();
            // the driver: a separate thread that posts the events the global-hotkey thread would post
            let (tx, rx) = mpsc::channel::<(u64, HotkeyAction)>();
            let driver = std::thread::spawn(move || {
                let t0 = Instant::now();
                for (at_s, a) in [
                    (0u64, HotkeyAction::ToggleReplay),
                    (34, HotkeyAction::SaveReplay),
                    (44, HotkeyAction::SaveReplay),
                ] {
                    let due = t0 + Duration::from_secs(at_s);
                    while Instant::now() < due {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    let _ = tx.send((at_s, a));
                }
            });
            let t0 = Instant::now();
            let mut outcomes: Vec<(u64, Option<Outcome>)> = Vec::new();
            let mut seen_states = std::collections::BTreeSet::new();
            let mut switched = (false, false);
            let mut shown_during_export = false;
            let mut last_shown = Instant::now() - Duration::from_secs(10);
            let mut lang_now = lang;
            while t0.elapsed() < Duration::from_secs(66) {
                while let Ok((at, a)) = rx.try_recv() {
                    let o = p.on_hotkey(a, Instant::now());
                    outcomes.push((at, o));
                }
                p.tick(Instant::now());
                let el = t0.elapsed().as_secs();
                seen_states.insert(p.ctl.status().state.key());
                // language change while buffering (12 s) and again while the second clip is being written (46 s)
                if el >= 12 && !switched.0 {
                    lang_now = if lang == Lang::PL { Lang::EN } else { Lang::PL };
                    localization::set_current(lang_now);
                    switched.0 = true;
                }
                if el >= 46 && !switched.1 {
                    lang_now = lang;
                    localization::set_current(lang_now);
                    switched.1 = true;
                }
                // the window is hidden (no frames drawn) between 14 s and 24 s: capture must not depend on drawing
                let hidden = (14..24).contains(&el);
                if !hidden && last_shown.elapsed() >= Duration::from_millis(500) {
                    let ids = frame_ids(&ctx, &mut p);
                    last_shown = Instant::now();
                    let st = p.ctl.status();
                    let shown = text_of(&ids, "mf.rp.state").expect("state label");
                    assert_eq!(
                        shown,
                        st.state.msg().render_in(lang_now),
                        "{lang:?} at {el} s"
                    );
                    if st.state == ReplayState::SavingClip {
                        shown_during_export = true;
                    }
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            driver.join().expect("driver");
            println!("PANEL {} outcomes {outcomes:?}", lang.tag());
            println!("PANEL {} states seen {seen_states:?}", lang.tag());
            assert_eq!(
                outcomes.len(),
                3,
                "all three driver events arrived and were handled: {outcomes:?}"
            );
            assert!(
                matches!(outcomes[0].1, Some(Outcome::Enabled)),
                "{outcomes:?}"
            );
            for (at, o) in &outcomes[1..] {
                assert!(
                    matches!(
                        o,
                        Some(Outcome::SaveAccepted {
                            requested_ms: 15_000,
                            ..
                        })
                    ),
                    "save at {at} s: {o:?}"
                );
            }
            assert!(
                seen_states.contains("buffering") || seen_states.contains("history-available"),
                "{seen_states:?}"
            );
            assert!(
                shown_during_export,
                "the saving state was shown at least once"
            );
            // the second save may still be running: wait (bounded) for both
            let until = Instant::now() + Duration::from_secs(60);
            let mut finished = 0;
            while Instant::now() < until {
                p.tick(Instant::now());
                finished = std::fs::read_dir(&clips)
                    .expect("clips")
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().ends_with(".mp4"))
                    .count();
                if finished >= 2 && p.ctl.status().state != ReplayState::SavingClip {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            assert_eq!(finished, 2, "two clips in the test library");
            for e in std::fs::read_dir(&clips).expect("clips").flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                assert!(
                    !n.starts_with('.') && n.ends_with(".mp4"),
                    "technical file: {n}"
                );
                let frames = replay_engine::verify::read_frames(
                    &ffmpeg_dir().join("ffmpeg.exe"),
                    &e.path(),
                    Some(&w.join("calls.log")),
                )
                .expect("decode");
                let seq = replay_engine::verify::check_sequence(&frames);
                println!("PANEL {} clip {n}: {seq:?}", lang.tag());
                assert_eq!(seq.frames, 900, "15 s of pictures at 60 fps: {seq:?}");
                assert_eq!(
                    (seq.gaps, seq.repeats, seq.unreadable, seq.out_of_order),
                    (0, 0, 0, 0)
                );
            }
            let st = p.ctl.status();
            assert!(
                st.state.capturing(),
                "capture went on through both saves and both language changes: {:?}",
                st.state
            );
            let encoder_starts = std::fs::read_to_string(w.join("calls.log"))
                .unwrap_or_default()
                .lines()
                .filter(|l| l.contains("\"tag\":\"session\""))
                .count();
            assert_eq!(encoder_starts, 1, "one encoder for the whole session");
            // closing the application: disable, then a new panel reads the same settings and starts OFF (no autostart)
            p.apply(Act::TurnOff);
            let until = Instant::now() + Duration::from_secs(60);
            while Instant::now() < until && p.ctl.status().state != ReplayState::Disabled {
                p.tick(Instant::now());
                std::thread::sleep(Duration::from_millis(100));
            }
            assert_eq!(p.ctl.status().state, ReplayState::Disabled);
            drop(p);
            let left: Vec<_> = std::fs::read_dir(w.join("buffer"))
                .map(|r| r.flatten().map(|e| e.file_name()).collect())
                .unwrap_or_default();
            assert!(
                left.is_empty(),
                "the private buffer is gone after the close: {left:?}"
            );
            let (b2, _) = real_backend(&w, 30);
            let p2 = ReplayPanel::with_backend(&sd, Box::new(b2));
            assert_eq!(
                p2.ctl.status().state,
                ReplayState::Disabled,
                "autostart is off after a restart"
            );
            assert_eq!(p2.ctl.settings().history_s, 30);
            assert_eq!(p2.ctl.settings().save_s, 15);
            localization::set_current(Lang::EN);
        }
    }
}
