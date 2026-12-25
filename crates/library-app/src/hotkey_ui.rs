//! "Skróty klawiszowe" (Task 035, Phase 06-I, ADR 0067): the settings panel of the global hotkeys and the dispatcher between the registrar
//! thread and the application.
//!
//! * The configuration (what the user asked for) and the last report of the registrar (what is really registered) are kept apart and both shown.
//! * The registrar thread runs only while at least one hotkey is wanted (master switch on, action on, valid combination); otherwise it is
//!   stopped (on a helper thread, the UI thread never waits) after releasing every registration.
//! * Editing a combination reads only the key events of this program's own egui window, only while the field is in editing mode with the panel
//!   visible and the window focused and not minimised (otherwise editing ends), and consumes them; registrations stay (a change is registered
//!   before the old one is released) but triggers are dropped meanwhile, so editing never starts a recording. Nothing but the resulting
//!   combination is kept (no key history, no key logging). A combination that is currently registered (by this or another program) never
//!   reaches the window while editing: the system delivers it as a hotkey.
//! * A trigger is accepted only when, at the moment it is taken, the configuration still wants exactly that action with exactly that combination
//!   (a trigger queued before switching off or changing the combination is dropped).

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::Duration;

use eframe::egui;
use localization::{Msg, t};

use crate::hotkey_sys::{HotkeyService, StopResult};
use crate::hotkeys::{
    self, ApplyReport, Binding, HotkeyAction, HotkeyConfig, Inactive, LoadProblem, LoadStatus,
    MOD_ALT, MOD_CONTROL, MOD_SHIFT, RegOutcome,
};

/// At most this many event-log lines wait for the application to take them.
const MAX_LOG: usize = 256;
/// How long stopping the registrar may wait for its confirmation.
const STOP_WAIT: Duration = Duration::from_secs(1);

/// The virtual-key code of an egui key that a hotkey may use (`None` = not offered).
pub fn vk_of(key: egui::Key) -> Option<u16> {
    use egui::Key as K;
    let letters = [
        K::A,
        K::B,
        K::C,
        K::D,
        K::E,
        K::F,
        K::G,
        K::H,
        K::I,
        K::J,
        K::K,
        K::L,
        K::M,
        K::N,
        K::O,
        K::P,
        K::Q,
        K::R,
        K::S,
        K::T,
        K::U,
        K::V,
        K::W,
        K::X,
        K::Y,
        K::Z,
    ];
    if let Some(i) = letters.iter().position(|k| *k == key) {
        return Some(0x41 + i as u16);
    }
    let digits = [
        K::Num0,
        K::Num1,
        K::Num2,
        K::Num3,
        K::Num4,
        K::Num5,
        K::Num6,
        K::Num7,
        K::Num8,
        K::Num9,
    ];
    if let Some(i) = digits.iter().position(|k| *k == key) {
        return Some(0x30 + i as u16);
    }
    let fkeys = [
        K::F1,
        K::F2,
        K::F3,
        K::F4,
        K::F5,
        K::F6,
        K::F7,
        K::F8,
        K::F9,
        K::F10,
        K::F11,
        K::F12,
        K::F13,
        K::F14,
        K::F15,
        K::F16,
        K::F17,
        K::F18,
        K::F19,
        K::F20,
        K::F21,
        K::F22,
        K::F23,
        K::F24,
    ];
    if let Some(i) = fkeys.iter().position(|k| *k == key) {
        return Some(0x70 + i as u16);
    }
    Some(match key {
        K::Insert => 0x2D,
        K::Delete => 0x2E,
        K::Home => 0x24,
        K::End => 0x23,
        K::PageUp => 0x21,
        K::PageDown => 0x22,
        K::Pause => 0x13,
        _ => return None,
    })
}

/// The text of a registration error code.
fn code_text(code: u32) -> Msg {
    match code {
        hotkeys::ERROR_HOTKEY_ALREADY_REGISTERED => Msg::new("hk.code.already-registered"),
        hotkeys::ERROR_HOTKEY_NOT_REGISTERED => Msg::new("hk.code.not-registered"),
        c => Msg::new("hk.code.other").text("code", c.to_string()),
    }
}

/// Registrations whose release was not confirmed: `binding (code N)`, joined (bindings and codes are not translated).
fn unreleased_list<'a>(items: impl Iterator<Item = (String, u32)> + 'a) -> String {
    items
        .map(|(b, c)| {
            Msg::new("hk.unreleased-item")
                .text("binding", b)
                .text("code", c.to_string())
                .render()
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Sets the accessibility id of a widget (UI Automation `AutomationId`): stable, independent of the shown text and of the interface language.
fn a11y_id(ui: &egui::Ui, r: &egui::Response, id: &str) {
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_author_id(id.to_string()));
}

/// How serious a shown state is (colour only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Ok,
    Neutral,
    Problem,
}

/// The window cannot take a key press now: not focused or minimised.
fn window_inactive(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        let v = i.viewport();
        !i.focused || v.focused == Some(false) || v.minimized == Some(true)
    })
}

/// The settings panel and the dispatcher.
pub struct HotkeyPanel {
    path: PathBuf,
    cfg: HotkeyConfig,
    load: LoadStatus,
    /// A file of an unsupported format is not overwritten until the user restores the defaults.
    save_blocked: bool,
    save_error: Option<Msg>,
    service: Option<HotkeyService>,
    /// Task 056: the registrar thread works on a stand-in (nothing is registered in the system): the tests of the view tree and the evidence build.
    #[cfg(test)]
    fictional_registrar: bool,
    service_error: Option<Msg>,
    /// Generation of the configuration last sent to the registrar.
    generation: u64,
    /// The report of the registrar for `generation` (None = not yet / no registrar).
    report: Option<ApplyReport>,
    /// Registrations whose release was not confirmed when the registrar was stopped.
    stop_problem: Option<Msg>,
    /// The configuration changed: the registrar must be brought in line at the next tick.
    dirty: bool,
    open: bool,
    editing: Option<HotkeyAction>,
    edit_problem: Option<Msg>,
    /// After an edit: (action, new combination, previous combination). If the system refuses the new one while the previous one was not
    /// registered (no refused change is then reported), the configuration still returns to the previous one.
    /// The last element is the generation it belongs to (set by the first sync after the edit); a report of any other generation discards it.
    pending_revert: Option<(HotkeyAction, Binding, Binding, Option<u64>)>,
    /// A registrar being stopped on a helper thread (the UI thread never waits for the confirmation): its thread id and the result channel.
    /// While it is pending no new registrar starts (a new one could otherwise be refused by the old thread's registrations).
    stopping: Option<(u32, Receiver<StopResult>)>,
    notice: Option<Msg>,
    log: Vec<(String, String)>,
    /// Accepted triggers, triggers dropped while editing, triggers dropped as stale (configuration changed meanwhile).
    pub accepted: u64,
    pub dropped_editing: u64,
    pub dropped_stale: u64,
}

impl std::fmt::Debug for HotkeyPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HotkeyPanel")
            .field("cfg", &self.cfg)
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

impl HotkeyPanel {
    /// Reads `<settings>/hotkeys.txt`. Nothing is registered here: the registrar starts at the first tick, and only if the settings want it.
    pub fn new(settings_dir: &Path) -> Self {
        let path = settings_dir.join(hotkeys::FILE_NAME);
        let (cfg, load) = hotkeys::load(&path);
        // a file of a newer format, or one that could not be read at all (e.g. locked by another program), is not overwritten implicitly
        let save_blocked = matches!(
            load,
            LoadStatus::Problem(LoadProblem::Unsupported(_) | LoadProblem::Unreadable(_))
        );
        HotkeyPanel {
            path,
            cfg,
            load,
            save_blocked,
            save_error: None,
            service: None,
            #[cfg(test)]
            fictional_registrar: false,
            service_error: None,
            generation: 0,
            report: None,
            stop_problem: None,
            dirty: true,
            open: false,
            editing: None,
            edit_problem: None,
            pending_revert: None,
            stopping: None,
            notice: None,
            log: Vec::new(),
            accepted: 0,
            dropped_editing: 0,
            dropped_stale: 0,
        }
    }

    pub fn toggle(&mut self) {
        if self.open {
            // closing the panel ends editing: the keyboard is never read while the field is not visible
            self.cancel_editing();
        }
        self.open = !self.open;
        let open = self.open;
        self.push_log("hotkey-panel", format!("\"open\":{open}"));
    }

    #[cfg(test)]
    pub fn config(&self) -> &HotkeyConfig {
        &self.cfg
    }

    fn push_log(&mut self, kind: &str, fields: String) {
        if self.log.len() < MAX_LOG {
            self.log.push((kind.to_string(), fields));
        }
    }

    /// Event-log lines for the application's event log (no key presses: actions, combinations of the settings, ids, states).
    pub fn take_log(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.log)
    }

    fn save(&mut self) {
        if self.save_blocked {
            self.save_error = Some(Msg::new("hk.save.blocked"));
            return;
        }
        match hotkeys::save(&self.path, &self.cfg) {
            Ok(()) => self.save_error = None,
            Err(e) => {
                self.save_error =
                    Some(Msg::new("hk.save.failed").text("detail", e.kind().to_string()));
            }
        }
    }

    /// The configuration changed through the panel: save it and bring the registrar in line.
    fn changed(&mut self) {
        self.save();
        self.dirty = true;
    }

    /// One tick (called from `App::logic`, also while the window is hidden): brings the registrar in line with the configuration, takes its
    /// report and returns the accepted triggers.
    pub fn poll(&mut self, ctx: &egui::Context) -> Vec<HotkeyAction> {
        // eframe skips `ui` (and so `capture_keys`) while the window is minimised: editing ends here too, otherwise every trigger would be
        // dropped as "editing" while the user is elsewhere
        if self.editing.is_some() && window_inactive(ctx) {
            self.cancel_editing();
        }
        self.collect_stop();
        if self.dirty && self.stopping.is_none() {
            self.dirty = false;
            self.sync(ctx);
        }
        self.take_report();
        let mut out = Vec::new();
        let triggers = match &self.service {
            None => Vec::new(),
            Some(s) => match s.take_triggers() {
                Ok(t) => t,
                Err(e) => {
                    // the thread ended on its own (fault): nothing is registered any more
                    self.service_error = Some(e.msg());
                    self.service = None;
                    self.report = None;
                    self.push_log("hotkey-service", "\"state\":\"gone\"".into());
                    Vec::new()
                }
            },
        };
        let wanted = self.cfg.wanted();
        for t in triggers {
            let action = t.action.key();
            if self.editing.is_some() {
                self.dropped_editing += 1;
                self.push_log(
                    "hotkey-dropped",
                    format!("\"action\":\"{action}\",\"why\":\"editing\""),
                );
            } else if !wanted.contains(&(t.action, t.binding)) {
                self.dropped_stale += 1;
                self.push_log(
                    "hotkey-dropped",
                    format!("\"action\":\"{action}\",\"why\":\"stale\""),
                );
            } else {
                self.accepted += 1;
                self.push_log(
                    "hotkey-trigger",
                    format!("\"action\":\"{action}\",\"binding\":\"{}\"", t.binding),
                );
                out.push(t.action);
            }
        }
        out
    }

    /// Ends the registrar without blocking the UI thread: a helper thread waits (bounded) for the confirmation; [`HotkeyPanel::collect_stop`]
    /// takes the result at a later tick.
    fn begin_stop(&mut self, s: HotkeyService, ctx: &egui::Context) {
        let tid = s.thread_id();
        let (tx, rx) = sync_channel::<StopResult>(1);
        let waker = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("mf-hotkeys-stop".into())
            .spawn(move || {
                let _ = tx.send(s.stop(STOP_WAIT));
                waker.request_repaint();
            });
        match spawned {
            Ok(_) => self.stopping = Some((tid, rx)),
            Err(_) => {
                // the closure (and the registrar) was dropped: its Drop stopped it with a bounded wait, the result is unknown
                self.stop_problem = Some(Msg::new("hk.stop.no-helper"));
                self.push_log(
                    "hotkey-service",
                    format!("\"state\":\"stop-not-confirmed\",\"thread\":{tid}"),
                );
            }
        }
    }

    /// Takes the result of a pending stop, if it has arrived.
    fn collect_stop(&mut self) {
        let Some((tid, rx)) = &self.stopping else {
            return;
        };
        let tid = *tid;
        match rx.try_recv() {
            Ok(r) => {
                self.stopping = None;
                self.on_stopped(tid, r);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.stopping = None;
                self.on_stopped(tid, StopResult::NotConfirmed);
            }
        }
    }

    /// Program end: releases synchronously (bounded) and logs the result, so the release on closing is visible in the event log.
    pub fn shutdown(&mut self) {
        if let Some((tid, rx)) = self.stopping.take() {
            let r = rx
                .recv_timeout(STOP_WAIT + Duration::from_millis(500))
                .unwrap_or(StopResult::NotConfirmed);
            self.on_stopped(tid, r);
        }
        if let Some(s) = self.service.take() {
            let tid = s.thread_id();
            let r = s.stop(STOP_WAIT);
            self.on_stopped(tid, r);
        }
    }

    fn on_stopped(&mut self, tid: u32, r: StopResult) {
        match r {
            StopResult::Stopped(left) if left.is_empty() => {
                self.stop_problem = None;
                self.push_log(
                    "hotkey-service",
                    format!("\"state\":\"stopped\",\"thread\":{tid},\"released\":true"),
                );
            }
            StopResult::Stopped(left) => {
                let codes = unreleased_list(left.iter().map(|l| (l.binding.to_string(), l.code)));
                self.stop_problem = Some(Msg::new("hk.stop.unreleased").text("list", codes));
                self.push_log("hotkey-service", format!("\"state\":\"stopped\",\"thread\":{tid},\"released\":false,\"unreleased\":{}", left.len()));
            }
            StopResult::NotConfirmed => {
                self.stop_problem = Some(Msg::new("hk.stop.not-confirmed"));
                self.push_log(
                    "hotkey-service",
                    format!("\"state\":\"stop-not-confirmed\",\"thread\":{tid}"),
                );
            }
        }
    }

    fn sync(&mut self, ctx: &egui::Context) {
        // editing does not suspend the registrations: a changed combination is registered before the previous one is released, and
        // triggers that arrive while editing are dropped in `poll`
        let wanted = self.cfg.wanted();
        self.generation += 1;
        let generation = self.generation;
        self.report = None;
        // a pending revert belongs to the first sync after its edit only; any later sync (or a stop) discards it
        self.pending_revert = match self.pending_revert.take() {
            Some((a, n, o, None)) if !wanted.is_empty() => Some((a, n, o, Some(generation))),
            _ => None,
        };
        if wanted.is_empty() {
            if let Some(s) = self.service.take() {
                self.begin_stop(s, ctx);
            }
            self.service_error = None;
            return;
        }
        if self.service.is_none() {
            let waker = ctx.clone();
            let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || waker.request_repaint());
            #[cfg(test)]
            let started = if self.fictional_registrar {
                HotkeyService::start_fictional(wake)
            } else {
                HotkeyService::start(wake)
            };
            #[cfg(not(test))]
            let started = HotkeyService::start(wake);
            match started {
                Ok(s) => {
                    self.push_log(
                        "hotkey-service",
                        format!("\"state\":\"started\",\"thread\":{}", s.thread_id()),
                    );
                    self.service = Some(s);
                    self.service_error = None;
                }
                Err(e) => {
                    self.service_error = Some(e.msg());
                    self.push_log("hotkey-service", "\"state\":\"start-failed\"".into());
                    return;
                }
            }
        }
        if let Some(s) = &self.service
            && let Err(e) = s.apply(generation, wanted)
        {
            self.service_error = Some(e.msg());
        }
    }

    fn take_report(&mut self) {
        let Some(s) = &self.service else { return };
        if self.report.is_some() {
            return;
        }
        let st = s.status();
        if let Some(code) = st.fault {
            self.service_error =
                Some(Msg::new("hk.service.loop-failed").text("code", code.to_string()));
        }
        if st.generation != self.generation {
            return;
        }
        let tid = s.thread_id();
        let mut revert = Vec::new();
        for (action, binding, outcome) in &st.report.results {
            let a = action.key();
            let fields = match outcome {
                RegOutcome::Registered { id } => {
                    format!(
                        "\"action\":\"{a}\",\"binding\":\"{binding}\",\"state\":\"registered\",\"id\":{id},\"thread\":{tid}"
                    )
                }
                RegOutcome::Failed { code } => {
                    format!(
                        "\"action\":\"{a}\",\"binding\":\"{binding}\",\"state\":\"failed\",\"code\":{code}"
                    )
                }
                RegOutcome::ChangeFailed { code, kept } => {
                    revert.push((*action, *binding, *kept, *code));
                    format!(
                        "\"action\":\"{a}\",\"binding\":\"{binding}\",\"state\":\"change-failed\",\"code\":{code},\"kept\":\"{kept}\""
                    )
                }
            };
            self.push_log("hotkey-registration", fields);
        }
        for u in &st.report.unreleased {
            let fields = format!(
                "\"action\":\"{}\",\"binding\":\"{}\",\"state\":\"release-not-confirmed\",\"id\":{},\"code\":{}",
                u.action.key(),
                u.binding,
                u.id,
                u.code
            );
            self.push_log("hotkey-registration", fields);
        }
        let mut restore = None;
        if let Some((action, new, old, Some(g))) = self.pending_revert.take()
            && g == st.generation
            && let Some((_, _, RegOutcome::Failed { code })) = st
                .report
                .results
                .iter()
                .find(|(a, b, _)| *a == action && *b == new)
        {
            restore = Some((action, new, old, *code));
        }
        self.report = Some(st.report);
        // a refused change: the previous combination is still registered and active, so the configuration returns to it (never shows a
        // combination that does not work as if it did)
        for (action, wanted, kept, code) in revert {
            if let Some(c) = self.cfg.get_mut(action) {
                c.binding = Some(kept);
            }
            self.notice = Some(
                Msg::new("hk.notice.change-kept")
                    .sub("action", action.label())
                    .text("wanted", wanted.to_string())
                    .sub("why", code_text(code))
                    .text("kept", kept.to_string()),
            );
            self.changed();
        }
        // the new combination was refused and the previous one was not registered: the configuration returns to it, its real state follows
        // from the next report (nothing is claimed here)
        if let Some((action, wanted, old, code)) = restore {
            if let Some(c) = self.cfg.get_mut(action) {
                c.binding = Some(old);
            }
            self.notice = Some(
                Msg::new("hk.notice.change-restored")
                    .sub("action", action.label())
                    .text("wanted", wanted.to_string())
                    .sub("why", code_text(code))
                    .text("old", old.to_string()),
            );
            self.changed();
        }
    }

    /// The state of one action as shown: what is wanted and what is really registered.
    pub fn state_text(&self, a: HotkeyAction) -> (Msg, Severity) {
        if !a.implemented() {
            return (Msg::new("hk.state.not-implemented"), Severity::Neutral);
        }
        if self.editing == Some(a) {
            return (Msg::new("hk.state.editing"), Severity::Neutral);
        }
        let unreleased = self
            .report
            .as_ref()
            .map(|r| {
                unreleased_list(
                    r.unreleased
                        .iter()
                        .filter(|u| u.action == a)
                        .map(|u| (u.binding.to_string(), u.code)),
                )
            })
            .unwrap_or_default();
        let (text, sev) = match self.cfg.inactive_reason(a) {
            Some(Inactive::MasterOff) => (Msg::new("hk.state.master-off"), Severity::Neutral),
            Some(Inactive::Disabled) => (Msg::new("hk.state.disabled"), Severity::Neutral),
            Some(Inactive::NoBinding) => (Msg::new("hk.state.no-binding"), Severity::Neutral),
            Some(Inactive::Invalid(p)) => (
                Msg::new("hk.state.invalid").sub("why", p.msg()),
                Severity::Problem,
            ),
            Some(Inactive::Duplicate(o)) => (
                Msg::new("hk.state.duplicate").sub("action", o.label()),
                Severity::Problem,
            ),
            None => {
                if let Some(e) = &self.service_error {
                    (
                        Msg::new("hk.state.service-error").sub("error", e.clone()),
                        Severity::Problem,
                    )
                } else {
                    match self
                        .report
                        .as_ref()
                        .and_then(|r| r.results.iter().find(|(x, _, _)| *x == a))
                    {
                        None => (Msg::new("hk.state.registering"), Severity::Neutral),
                        Some((_, b, RegOutcome::Registered { .. })) => (
                            Msg::new("hk.state.registered").text("binding", b.to_string()),
                            Severity::Ok,
                        ),
                        Some((_, b, RegOutcome::Failed { code })) => (
                            Msg::new("hk.state.failed")
                                .text("binding", b.to_string())
                                .sub("why", code_text(*code)),
                            Severity::Problem,
                        ),
                        Some((_, b, RegOutcome::ChangeFailed { code, kept })) => (
                            Msg::new("hk.state.change-failed")
                                .text("binding", b.to_string())
                                .sub("why", code_text(*code))
                                .text("kept", kept.to_string()),
                            Severity::Problem,
                        ),
                    }
                }
            }
        };
        if unreleased.is_empty() {
            (text, sev)
        } else {
            (
                Msg::new("hk.state.with-unreleased")
                    .sub("state", text)
                    .text("list", unreleased),
                Severity::Problem,
            )
        }
    }

    /// Task 056: from now on the registrar thread of this panel is a stand-in (nothing is registered in the system).
    #[cfg(test)]
    pub fn use_fictional_registrar(&mut self) {
        self.fictional_registrar = true;
    }

    /// The combination of the action as text, but ONLY while it is really registered now (the Start screen shows a shortcut only when it works).
    pub fn active_binding_text(&self, a: HotkeyAction) -> Option<String> {
        if self.service_error.is_some() {
            return None;
        }
        let b = self.cfg.get(a).and_then(|c| c.binding)?;
        self.report
            .as_ref()?
            .results
            .iter()
            .any(|(x, rb, o)| *x == a && *rb == b && matches!(o, RegOutcome::Registered { .. }))
            .then(|| b.to_string())
    }

    /// Whether the action is really registered now (tests).
    #[cfg(test)]
    pub fn is_registered(&self, a: HotkeyAction) -> bool {
        self.service_error.is_none()
            && self.report.as_ref().is_some_and(|r| {
                r.results.iter().any(|(x, b, o)| {
                    *x == a
                        && matches!(o, RegOutcome::Registered { .. })
                        && self.cfg.get(a).and_then(|c| c.binding) == Some(*b)
                })
            })
    }

    fn start_editing(&mut self, a: HotkeyAction) {
        if !a.implemented() {
            return;
        }
        self.editing = Some(a);
        self.edit_problem = None;
        self.push_log(
            "hotkey-edit",
            format!("\"action\":\"{}\",\"state\":\"start\"", a.key()),
        );
    }

    fn cancel_editing(&mut self) {
        if let Some(a) = self.editing.take() {
            self.edit_problem = None;
            self.push_log(
                "hotkey-edit",
                format!("\"action\":\"{}\",\"state\":\"cancel\"", a.key()),
            );
        }
    }

    /// Reads key events of this window while a combination is being edited (call early in the frame, before anything else reads keys). The
    /// events are consumed so they reach no other shortcut of the window. Outside editing nothing is read.
    pub fn capture_keys(&mut self, ctx: &egui::Context) {
        let Some(action) = self.editing else { return };
        // the field must be visible and the window focused: otherwise editing ends and nothing is read
        if !self.open || window_inactive(ctx) {
            self.cancel_editing();
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = e
            else {
                continue;
            };
            if key == egui::Key::Escape && modifiers.is_none() {
                self.cancel_editing();
                break;
            }
            let Some(vk) = vk_of(key) else {
                self.edit_problem = Some(hotkeys::BindingProblem::UnknownKey.msg());
                continue;
            };
            let mut mods = 0;
            if modifiers.ctrl || modifiers.command {
                mods |= MOD_CONTROL;
            }
            if modifiers.alt {
                mods |= MOD_ALT;
            }
            if modifiers.shift {
                mods |= MOD_SHIFT;
            }
            let b = Binding { mods, vk };
            if let Some(p) = b.problem() {
                self.edit_problem = Some(
                    Msg::new("hk.edit.problem")
                        .text("binding", b.to_string())
                        .sub("why", p.msg()),
                );
                continue;
            }
            if let Some(other) = self
                .cfg
                .actions
                .iter()
                .find(|c| c.action != action && c.binding == Some(b))
            {
                self.edit_problem = Some(
                    Msg::new("hk.edit.duplicate")
                        .text("binding", b.to_string())
                        .sub("action", other.action.label()),
                );
                continue;
            }
            let previous = self.cfg.get(action).and_then(|c| c.binding);
            if let Some(c) = self.cfg.get_mut(action) {
                c.binding = Some(b);
            }
            self.editing = None;
            self.pending_revert = previous
                .filter(|p| *p != b && self.cfg.wanted().iter().any(|(a, _)| *a == action))
                .map(|p| (action, b, p, None));
            self.edit_problem = None;
            self.notice = HotkeyConfig::reserved_for_future(b).map(|f| {
                Msg::new("hk.notice.future")
                    .text("binding", b.to_string())
                    .sub("action", f.label())
            });
            self.push_log(
                "hotkey-edit",
                format!(
                    "\"action\":\"{}\",\"state\":\"done\",\"binding\":\"{b}\"",
                    action.key()
                ),
            );
            self.changed();
            break;
        }
        // consumed: the keys typed into the field reach nothing else (and are not kept anywhere)
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::Key { .. }
                        | egui::Event::Text(_)
                        | egui::Event::Copy
                        | egui::Event::Cut
                        | egui::Event::Paste(_)
                )
            })
        });
    }

    fn set_master(&mut self, on: bool) {
        if self.cfg.master != on {
            self.cfg.master = on;
            self.push_log("hotkey-config", format!("\"master\":{on}"));
            self.changed();
        }
    }

    fn set_enabled(&mut self, a: HotkeyAction, on: bool) {
        if let Some(c) = self.cfg.get_mut(a)
            && c.enabled != on
        {
            c.enabled = on;
            self.push_log(
                "hotkey-config",
                format!("\"action\":\"{}\",\"enabled\":{on}", a.key()),
            );
            self.changed();
        }
    }

    /// Restores the default combinations and individual switches; the master switch stays as it is (restoring does not register anything
    /// the user did not switch on). Clears the protection of a file in an unsupported format (an explicit choice of the user).
    fn restore_defaults(&mut self) {
        let master = self.cfg.master;
        self.cfg = HotkeyConfig {
            master,
            ..HotkeyConfig::default()
        };
        self.save_blocked = false;
        self.notice = None;
        self.push_log("hotkey-config", "\"restored\":\"defaults\"".into());
        self.changed();
    }

    fn load_text(&self) -> Option<Msg> {
        match &self.load {
            LoadStatus::Missing | LoadStatus::Loaded => None,
            LoadStatus::Problem(LoadProblem::Damaged(w)) => {
                Some(Msg::new("hk.load.damaged").text("detail", w.clone()))
            }
            LoadStatus::Problem(LoadProblem::Unsupported(v)) => Some(
                Msg::new("hk.load.unsupported")
                    .text("version", v.to_string())
                    .sub("restore", Msg::new("hk.restore")),
            ),
            LoadStatus::Problem(LoadProblem::Unreadable(w)) => Some(
                Msg::new("hk.load.unreadable")
                    .text("detail", w.clone())
                    .sub("restore", Msg::new("hk.restore")),
            ),
        }
    }

    /// The stable accessibility id of the settings-file notice (L-262): one per kind of problem, independent of the shown text and language.
    fn load_id(&self) -> Option<&'static str> {
        match &self.load {
            LoadStatus::Missing | LoadStatus::Loaded => None,
            LoadStatus::Problem(LoadProblem::Damaged(_)) => Some("mf.hk.load.damaged"),
            LoadStatus::Problem(LoadProblem::Unsupported(_)) => Some("mf.hk.load.unsupported"),
            LoadStatus::Problem(LoadProblem::Unreadable(_)) => Some("mf.hk.load.unreadable"),
        }
    }

    fn color(sev: Severity, ui: &egui::Ui) -> egui::Color32 {
        match sev {
            Severity::Ok => egui::Color32::from_rgb(110, 200, 120),
            Severity::Neutral => ui.visuals().weak_text_color(),
            Severity::Problem => egui::Color32::from_rgb(240, 170, 60),
        }
    }

    /// Draws the panel window (when open).
    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let mut open = true;
        let mut act: Option<PanelAct> = None;
        // the id does not come from the (translated) title: a language switch keeps the window, its position and size
        egui::Window::new(t("hk.title"))
            .id(egui::Id::unique("mf.hk.window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .constrain_to(crate::start_ui::below_nav(ctx))
            .max_height(crate::start_ui::below_nav(ctx).height() - 44.0)
            .vscroll(true)
            .show(ctx, |ui| act = self.body(ui));
        match act {
            Some(PanelAct::Master(on)) => self.set_master(on),
            Some(PanelAct::Enabled(a, on)) => self.set_enabled(a, on),
            Some(PanelAct::Edit(a)) => self.start_editing(a),
            Some(PanelAct::Cancel) => self.cancel_editing(),
            Some(PanelAct::Restore) => self.restore_defaults(),
            None => {}
        }
        if !open {
            self.cancel_editing();
            self.toggle();
        }
    }

    fn body(&self, ui: &mut egui::Ui) -> Option<PanelAct> {
        let mut act = None;
        if let Some(m) = self.load_text() {
            let r = ui.colored_label(egui::Color32::from_rgb(240, 170, 60), m.render());
            if let Some(id) = self.load_id() {
                a11y_id(ui, &r, id);
            }
        }
        let mut master = self.cfg.master;
        let r = ui
            .checkbox(&mut master, t("hk.master"))
            .on_hover_text(t("hk.master.hint"));
        a11y_id(ui, &r, "mf.hk.master");
        if r.changed() {
            act = Some(PanelAct::Master(master));
        }
        ui.small(
            Msg::new("hk.master.note")
                .sub("recorder", Msg::new("nav.recorder"))
                .render(),
        );
        ui.separator();
        egui::Grid::new("hotkey-grid")
            .num_columns(4)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                for a in HotkeyAction::ALL {
                    if a.implemented() {
                        let c = self.cfg.get(a);
                        ui.label(a.label().render());
                        // the combination itself is never translated (key names)
                        let binding = c
                            .and_then(|c| c.binding)
                            .map_or_else(|| t("common.none"), |b| b.to_string());
                        if self.editing == Some(a) {
                            ui.label(egui::RichText::new(t("hk.edit.prompt")).strong());
                            let r = ui.button(t("hk.edit.cancel"));
                            a11y_id(ui, &r, "mf.hk.cancel");
                            if r.clicked() {
                                act = Some(PanelAct::Cancel);
                            }
                        } else {
                            let r = ui.label(egui::RichText::new(binding).monospace());
                            a11y_id(ui, &r, &format!("mf.hk.binding.{}", a.key()));
                            let r = ui
                                .add_enabled(
                                    self.editing.is_none(),
                                    egui::Button::new(
                                        Msg::new("hk.edit.button")
                                            .sub("action", a.label())
                                            .render(),
                                    ),
                                )
                                .on_hover_text(t("hk.edit.hint"));
                            a11y_id(ui, &r, &format!("mf.hk.edit.{}", a.key()));
                            if r.clicked() {
                                act = Some(PanelAct::Edit(a));
                            }
                        }
                        let mut on = c.is_some_and(|c| c.enabled);
                        let r = ui.checkbox(
                            &mut on,
                            Msg::new("hk.enabled").sub("action", a.label()).render(),
                        );
                        a11y_id(ui, &r, &format!("mf.hk.enabled.{}", a.key()));
                        if r.changed() {
                            act = Some(PanelAct::Enabled(a, on));
                        }
                        ui.end_row();
                    } else {
                        ui.label(egui::RichText::new(a.label().render()).weak());
                        ui.label(
                            egui::RichText::new(a.default_binding().to_string())
                                .monospace()
                                .weak(),
                        );
                        ui.label(egui::RichText::new(t("hk.unavailable")).weak());
                        ui.label("");
                        ui.end_row();
                    }
                    let (text, sev) = self.state_text(a);
                    ui.label("");
                    let r = ui.label(
                        egui::RichText::new(Msg::new("hk.state").sub("state", text).render())
                            .color(Self::color(sev, ui))
                            .small(),
                    );
                    a11y_id(ui, &r, &format!("mf.hk.state.{}", a.key()));
                    ui.end_row();
                }
            });
        if let Some(p) = &self.edit_problem {
            let r = ui.colored_label(egui::Color32::from_rgb(240, 170, 60), p.render());
            a11y_id(ui, &r, "mf.hk.edit-problem");
        }
        if let Some(n) = &self.notice {
            let r = ui.colored_label(egui::Color32::from_rgb(240, 170, 60), n.render());
            a11y_id(ui, &r, "mf.hk.notice");
        }
        if let Some(e) = &self.save_error {
            ui.colored_label(egui::Color32::LIGHT_RED, e.render());
        }
        if let Some(p) = &self.stop_problem {
            ui.colored_label(egui::Color32::LIGHT_RED, p.render());
        }
        ui.separator();
        ui.horizontal(|ui| {
            let r = ui
                .add_enabled(self.editing.is_none(), egui::Button::new(t("hk.restore")))
                .on_hover_text(t("hk.restore.hint"));
            a11y_id(ui, &r, "mf.hk.restore");
            if r.clicked() {
                act = Some(PanelAct::Restore);
            }
        });
        let svc = match (&self.service, &self.service_error) {
            (_, Some(e)) => Msg::new("hk.service.state-error").sub("error", e.clone()),
            (Some(s), None) => {
                Msg::new("hk.service.state-active").text("thread", s.thread_id().to_string())
            }
            (None, None) => Msg::new("hk.service.state-idle"),
        };
        ui.small(svc.render());
        let u = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
        ui.small(
            Msg::new("hk.triggers")
                .num("accepted", u(self.accepted))
                .num("editing", u(self.dropped_editing))
                .num("stale", u(self.dropped_stale))
                .render(),
        );
        act
    }
}

impl Drop for HotkeyPanel {
    /// Closing the program releases every registration (the registrar's own `Drop` waits a bounded time for the confirmation).
    fn drop(&mut self) {
        self.shutdown();
    }
}

enum PanelAct {
    Master(bool),
    Enabled(HotkeyAction, bool),
    Edit(HotkeyAction),
    Cancel,
    Restore,
}

#[cfg(test)]
mod tests {
    //! The panel driven by synthetic egui input inside the test process (never the system's keyboard): editing, cancelling, refusing,
    //! the master switch, persistence. Registrations use the real registrar with combinations of F13–F24 only.
    use super::*;
    use std::time::Instant;

    fn dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("mf-hotkey-ui-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        d
    }

    fn key(k: egui::Key, m: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: m,
        }
    }

    fn frame(
        ctx: &egui::Context,
        p: &mut HotkeyPanel,
        events: Vec<egui::Event>,
    ) -> Vec<HotkeyAction> {
        let raw = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut output = ctx.run_ui(raw, |ui| {
            p.capture_keys(ui.ctx());
            out = p.poll(ui.ctx());
            p.show(ui.ctx());
        });
        output.textures_delta.clear(); // the test never paints
        out
    }

    /// A press and its release (egui reports a second press of a key that is still down as a repeat).
    fn tap(k: egui::Key, m: egui::Modifiers) -> Vec<egui::Event> {
        let mut up = key(k, m);
        if let egui::Event::Key { pressed, .. } = &mut up {
            *pressed = false;
        }
        vec![key(k, m), up]
    }

    fn csa() -> egui::Modifiers {
        egui::Modifiers {
            ctrl: true,
            shift: true,
            alt: true,
            command: true,
            mac_cmd: false,
        }
    }

    fn wait_registered(ctx: &egui::Context, p: &mut HotkeyPanel, a: HotkeyAction) -> bool {
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            frame(ctx, p, vec![]);
            if p.is_registered(a) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// Ticks until a pending stop of the registrar has been confirmed (the UI thread never waits for it).
    fn wait_stopped(ctx: &egui::Context, p: &mut HotkeyPanel) -> bool {
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            frame(ctx, p, vec![]);
            if p.service.is_none() && p.stopping.is_none() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    const T: HotkeyAction = HotkeyAction::ToggleRecording;

    #[test]
    fn editing_reads_only_while_editing_refuses_bad_keys_and_never_triggers() {
        let d = dir("edit");
        let ctx = egui::Context::default();
        let mut p = HotkeyPanel::new(&d);
        p.toggle();
        // not editing: key events are left alone and change nothing
        frame(&ctx, &mut p, tap(egui::Key::F22, csa()));
        assert_eq!(
            p.config().get(T).and_then(|c| c.binding),
            Some(T.default_binding())
        );
        p.start_editing(T);
        // a refused combination keeps the editing mode and explains why
        frame(
            &ctx,
            &mut p,
            tap(
                egui::Key::A,
                egui::Modifiers {
                    ctrl: true,
                    alt: true,
                    command: true,
                    ..Default::default()
                },
            ),
        );
        assert_eq!(p.editing, Some(T));
        assert!(
            p.edit_problem
                .as_ref()
                .is_some_and(|t| t.render().contains("AltGr"))
        );
        frame(
            &ctx,
            &mut p,
            tap(
                egui::Key::F12,
                egui::Modifiers {
                    ctrl: true,
                    shift: true,
                    command: true,
                    ..Default::default()
                },
            ),
        );
        assert!(
            p.edit_problem
                .as_ref()
                .is_some_and(|t| t.render().contains("F12"))
        );
        frame(
            &ctx,
            &mut p,
            tap(
                egui::Key::Space,
                egui::Modifiers {
                    ctrl: true,
                    command: true,
                    ..Default::default()
                },
            ),
        );
        assert_eq!(p.editing, Some(T));
        // Esc cancels: the previous combination stays
        frame(&ctx, &mut p, tap(egui::Key::Escape, egui::Modifiers::NONE));
        assert_eq!(p.editing, None);
        assert_eq!(
            p.config().get(T).and_then(|c| c.binding),
            Some(T.default_binding())
        );
        assert!(
            !d.join(hotkeys::FILE_NAME).exists(),
            "cancelling writes nothing"
        );
        // a valid combination ends editing and is saved
        p.start_editing(T);
        frame(&ctx, &mut p, tap(egui::Key::F22, csa()));
        assert_eq!(p.editing, None);
        let want = Binding::parse("Ctrl+Alt+Shift+F22").expect("b");
        assert_eq!(p.config().get(T).and_then(|c| c.binding), Some(want));
        let (saved, st) = hotkeys::load(&d.join(hotkeys::FILE_NAME));
        assert_eq!(st, LoadStatus::Loaded);
        assert_eq!(saved.get(T).and_then(|c| c.binding), Some(want));
        assert!(!saved.master, "editing never switches hotkeys on");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_master_switch_registers_releases_and_keeps_assignments_and_triggers_during_editing_are_dropped()
     {
        let d = dir("master");
        let mut c = HotkeyConfig::default();
        let x = Binding::parse("Ctrl+Alt+Shift+F18").expect("b");
        c.get_mut(T).expect("t").binding = Some(x);
        hotkeys::save(&d.join(hotkeys::FILE_NAME), &c).expect("save");
        let ctx = egui::Context::default();
        let mut p = HotkeyPanel::new(&d);
        frame(&ctx, &mut p, vec![]);
        assert!(
            p.service.is_none(),
            "master off: no registrar thread at all"
        );
        p.set_master(true);
        assert!(wait_registered(&ctx, &mut p, T));
        let id = p
            .report
            .as_ref()
            .and_then(|r| match r.results[0].2 {
                RegOutcome::Registered { id } => Some(id),
                _ => None,
            })
            .expect("id");
        // the handling path: a WM_HOTKEY posted to the own registrar thread is accepted as the action
        p.service
            .as_ref()
            .expect("svc")
            .post_hotkey(usize::from(id), hotkeys::hotkey_lparam(x))
            .expect("post");
        let end = Instant::now() + Duration::from_secs(2);
        let mut got = Vec::new();
        while got.is_empty() && Instant::now() < end {
            got = frame(&ctx, &mut p, vec![]);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(got, vec![T]);
        // master off: released (confirmed on a helper thread, the UI thread does not wait), assignments and individual switch kept
        p.set_master(false);
        assert!(wait_stopped(&ctx, &mut p));
        assert!(p.stop_problem.is_none());
        assert!(!p.is_registered(T));
        assert_eq!(p.config().get(T).and_then(|c| c.binding), Some(x));
        assert!(p.config().get(T).expect("t").enabled);
        assert_eq!(p.state_text(T).0.key, "hk.state.master-off");
        // back on: the same combination again; the individual switch off releases it too
        p.set_master(true);
        assert!(wait_registered(&ctx, &mut p, T));
        p.set_enabled(T, false);
        assert!(wait_stopped(&ctx, &mut p));
        assert!(!p.is_registered(T));
        assert_eq!(p.state_text(T).0, Msg::new("hk.state.disabled"));
        p.set_enabled(T, true);
        assert!(wait_registered(&ctx, &mut p, T));
        // editing keeps the registration (a change is registered before the old one is released), but a trigger that arrives while editing
        // is dropped: editing never starts a recording
        p.toggle(); // open
        p.start_editing(T);
        p.dirty = true; // a sync while editing must not suspend the registration
        frame(&ctx, &mut p, vec![]);
        assert!(p.stopping.is_none(), "no stop while editing");
        assert!(
            wait_registered(&ctx, &mut p, T),
            "not suspended while editing"
        );
        assert_eq!(p.editing, Some(T));
        let id = p
            .report
            .as_ref()
            .and_then(|r| match r.results[0].2 {
                RegOutcome::Registered { id } => Some(id),
                _ => None,
            })
            .expect("id");
        p.service
            .as_ref()
            .expect("svc")
            .post_hotkey(usize::from(id), hotkeys::hotkey_lparam(x))
            .expect("post");
        let end = Instant::now() + Duration::from_secs(2);
        while p.dropped_editing == 0 && Instant::now() < end {
            assert!(
                frame(&ctx, &mut p, vec![]).is_empty(),
                "no action while editing"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(p.dropped_editing, 1);
        // closing the panel ends editing: no key is read while the field is not visible
        p.toggle();
        assert_eq!(p.editing, None);
        // ... also when the panel is hidden by any other path: the guard in `capture_keys` itself
        p.editing = Some(T);
        p.open = false;
        frame(&ctx, &mut p, tap(egui::Key::F21, csa()));
        assert_eq!(p.editing, None);
        assert_eq!(p.config().get(T).and_then(|c| c.binding), Some(x));
        // a minimised window ends editing in `poll` (eframe does not run `ui` while minimised)
        p.open = true;
        p.start_editing(T);
        let mut raw = egui::RawInput::default();
        raw.viewports.insert(
            egui::ViewportId::ROOT,
            egui::ViewportInfo {
                minimized: Some(true),
                ..Default::default()
            },
        );
        let mut output = ctx.run_ui(raw, |ui| {
            let _ = p.poll(ui.ctx());
        });
        output.textures_delta.clear();
        assert_eq!(p.editing, None, "minimised: editing ended");
        p.open = false;
        // a lost window focus ends editing too
        p.toggle();
        p.start_editing(T);
        let raw = egui::RawInput {
            focused: false,
            events: tap(egui::Key::F21, csa()),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| p.capture_keys(ui.ctx()));
        output.textures_delta.clear();
        assert_eq!(p.editing, None);
        assert_eq!(p.config().get(T).and_then(|c| c.binding), Some(x));
        p.toggle();
        // restore defaults keeps the master switch
        p.restore_defaults();
        frame(&ctx, &mut p, vec![]);
        assert!(p.config().master);
        assert_eq!(
            p.config().get(T).and_then(|c| c.binding),
            Some(T.default_binding())
        );
        p.set_master(false);
        assert!(wait_stopped(&ctx, &mut p));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_settings_file_that_cannot_be_read_is_not_overwritten() {
        let d = dir("unreadable");
        // a directory in place of the file: reading fails (as with a file locked by another program)
        std::fs::create_dir_all(d.join(hotkeys::FILE_NAME).join("x")).expect("dir");
        let mut p = HotkeyPanel::new(&d);
        assert!(matches!(
            p.load,
            LoadStatus::Problem(LoadProblem::Unreadable(_))
        ));
        assert!(!p.config().master, "never enabled implicitly");
        p.set_enabled(T, false);
        assert!(p.save_error.is_some(), "saving is blocked");
        assert!(
            d.join(hotkeys::FILE_NAME).join("x").is_dir(),
            "nothing replaced"
        );
        drop(p);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_refused_change_keeps_the_previous_combination_and_says_so() {
        let d = dir("change");
        let mut c = HotkeyConfig {
            master: true,
            ..HotkeyConfig::default()
        };
        let x = Binding::parse("Ctrl+Alt+Shift+F17").expect("b");
        let y = Binding::parse("Ctrl+Alt+Shift+F16").expect("b");
        c.get_mut(T).expect("t").binding = Some(x);
        hotkeys::save(&d.join(hotkeys::FILE_NAME), &c).expect("save");
        let ctx = egui::Context::default();
        let mut p = HotkeyPanel::new(&d);
        assert!(wait_registered(&ctx, &mut p, T));
        // another owner takes Y (a second registrar thread of this test process plays "another program")
        let svc = HotkeyService::start(Arc::new(|| {})).expect("other");
        svc.apply(1, vec![(HotkeyAction::ToggleRecording, y)])
            .expect("apply");
        let end = Instant::now() + Duration::from_secs(2);
        while svc.status().generation != 1 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(
            svc.status().report.results[0].2,
            RegOutcome::Registered { .. }
        ));
        // the panel changes X -> Y: refused by the system, X stays active and the configuration returns to X
        p.toggle(); // the field is edited only while the panel is open
        p.start_editing(T);
        frame(&ctx, &mut p, tap(egui::Key::F16, csa()));
        let end = Instant::now() + Duration::from_secs(3);
        while p.notice.is_none() && Instant::now() < end {
            frame(&ctx, &mut p, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        // refused with the system's code; the configuration returns to X and X is registered again
        assert!(
            p.notice
                .as_ref()
                .map(Msg::render)
                .is_some_and(|n| n.contains("1409") && n.contains("F17")),
            "{:?}",
            p.notice
        );
        assert_eq!(p.config().get(T).and_then(|c| c.binding), Some(x));
        assert!(wait_registered(&ctx, &mut p, T));
        assert_eq!(
            hotkeys::load(&d.join(hotkeys::FILE_NAME))
                .0
                .get(T)
                .and_then(|c| c.binding),
            Some(x),
            "the saved file also keeps X"
        );
        drop(svc);
        p.set_master(false);
        assert!(wait_stopped(&ctx, &mut p));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_of_an_unsupported_format_is_not_overwritten_until_defaults_are_restored() {
        let d = dir("unsupported");
        let f = d.join(hotkeys::FILE_NAME);
        let newer = HotkeyConfig {
            master: true,
            ..HotkeyConfig::default()
        }
        .encode()
        .replace("format=1", "format=9");
        std::fs::write(&f, &newer).expect("w");
        let ctx = egui::Context::default();
        let mut p = HotkeyPanel::new(&d);
        assert!(!p.config().master, "never enabled implicitly");
        p.set_enabled(T, false);
        assert_eq!(
            std::fs::read_to_string(&f).expect("r"),
            newer,
            "not overwritten"
        );
        assert!(p.save_error.is_some());
        p.restore_defaults();
        frame(&ctx, &mut p, vec![]);
        assert_eq!(hotkeys::load(&f).1, LoadStatus::Loaded);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// L-262: the settings-file notice carries a stable accessibility id per kind of problem, and the id reaches the accessibility tree (the
    /// UI Automation `AutomationId` the maintained UI scripts search) - independent of the shown text and of the interface language.
    #[test]
    fn the_settings_file_notice_has_a_stable_id_in_the_accessibility_tree() {
        let ids_in_tree = |p: &mut HotkeyPanel| -> Vec<String> {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let mut found = Vec::new();
            for _ in 0..2 {
                let raw = egui::RawInput::default();
                let mut output = ctx.run_ui(raw, |ui| p.show(ui.ctx()));
                output.textures_delta.clear();
                if let Some(u) = output.platform_output.accesskit_update {
                    found = u
                        .nodes
                        .iter()
                        .filter_map(|(_, n)| n.author_id().map(str::to_string))
                        .filter(|a| a.starts_with("mf.hk.load"))
                        .collect();
                }
            }
            found
        };
        let d = dir("notice-id");
        let f = d.join(hotkeys::FILE_NAME);
        std::fs::write(
            &f,
            "format=1
master=on
unknown-key=1
",
        )
        .expect("w");
        let mut p = HotkeyPanel::new(&d);
        assert!(matches!(
            p.load,
            LoadStatus::Problem(LoadProblem::Damaged(_))
        ));
        p.open = true;
        assert_eq!(ids_in_tree(&mut p), vec!["mf.hk.load.damaged".to_string()]);
        drop(p);
        std::fs::write(
            &f,
            HotkeyConfig::default()
                .encode()
                .replace("format=1", "format=9"),
        )
        .expect("w");
        let mut p = HotkeyPanel::new(&d);
        p.open = true;
        assert_eq!(
            ids_in_tree(&mut p),
            vec!["mf.hk.load.unsupported".to_string()]
        );
        drop(p);
        std::fs::write(&f, HotkeyConfig::default().encode()).expect("w");
        let mut p = HotkeyPanel::new(&d);
        p.open = true;
        assert!(ids_in_tree(&mut p).is_empty(), "no notice, no id");
        drop(p);
        let _ = std::fs::remove_dir_all(&d);
        // unreadable: a directory in place of the file (as in a_settings_file_that_cannot_be_read_is_not_overwritten)
        let d = dir("notice-id-unreadable");
        std::fs::create_dir_all(d.join(hotkeys::FILE_NAME).join("x")).expect("dir");
        let mut p = HotkeyPanel::new(&d);
        assert!(matches!(
            p.load,
            LoadStatus::Problem(LoadProblem::Unreadable(_))
        ));
        p.open = true;
        assert_eq!(
            ids_in_tree(&mut p),
            vec!["mf.hk.load.unreadable".to_string()]
        );
        drop(p);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn egui_keys_map_to_the_allowlist() {
        assert_eq!(vk_of(egui::Key::A), Some(0x41));
        assert_eq!(vk_of(egui::Key::Num7), Some(0x37));
        assert_eq!(vk_of(egui::Key::F9), Some(0x78));
        assert_eq!(vk_of(egui::Key::F24), Some(0x87));
        assert_eq!(vk_of(egui::Key::Pause), Some(0x13));
        assert_eq!(vk_of(egui::Key::Space), None);
        assert_eq!(vk_of(egui::Key::Escape), None);
        assert_eq!(vk_of(egui::Key::F25), None);
        for k in [
            egui::Key::A,
            egui::Key::F13,
            egui::Key::PageDown,
            egui::Key::Num0,
        ] {
            assert!(hotkeys::key_name(vk_of(k).expect("vk")).is_some());
        }
    }
}
