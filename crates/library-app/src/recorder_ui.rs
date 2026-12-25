//! "Nagrywanie okna" (Task 034, Phase 06-G, ADR 0066): the first window picker. The user sees the windows of the session (in the test mode of Task 034
//! only the windows of declared own processes), chooses ONE, and starts and stops its recording. The recording itself is the existing recording worker
//! (`mf-rec-worker`: source model -> `UserSelectedWindowPolicy` -> window backend -> recording core), started in a Job object that kills it with this window.
//!
//! Rules kept here:
//! * choosing an entry only marks it; nothing is captured until "Rozpocznij nagrywanie" is pressed;
//! * before the start the chosen window is described again (a stale choice - closed, re-created, another identity - is refused, never replaced);
//! * the state "Nagrywanie" is shown only after the worker confirmed the first picture of the source (`CAPTURING`); until then "Uruchamianie…";
//! * a lost source is shown as lost; the recording never switches to another window or a monitor, and a window that comes back as another identity
//!   is not recorded (the worker decides; this window only shows it);
//! * the list is built only when this window is opened or refreshed; it never captures anything and never makes thumbnails (icons only);
//! * titles, icons and image paths are shown on screen only: the optional event log (`--rec-event-log`) contains states, process ids and handles.
//!
//! One recording at a time, at most [`MAX_SECONDS`] seconds; the list holds at most `window_list::MAX_ENTRIES` entries.
//!
//! Task 035 (ADR 0067 §6): the buttons and the global hotkey use ONE action contract, [`Recorder::command`]: `Start` and `Stop` from the buttons,
//! `Toggle` from the hotkey. All of them go through the same start check, the same fresh description of the chosen window and the same worker
//! with `UserSelectedWindowPolicy`; the hotkey has no start path of its own. `Toggle` is ignored while starting or stopping, and hotkey commands
//! closer than [`HOTKEY_MIN_INTERVAL`] to the previous accepted one are ignored (counted in the event log).
//!
//! Task 036 (Phase 06-H, ADR 0068): a source mode "Okno / Monitor". In the monitor mode the list shows the monitors of the display topology - metadata
//! only, read on its own thread, never a picture or a thumbnail - and the user chooses ONE (choosing starts nothing). The start goes through the same
//! contract: [`Recorder::start_blocker`] refuses while the live monitor backend is blocked (`source_monitor::live_monitor_capture_released()`), and the
//! backend refuses again before any capture item; behind the block the choice is verified against a fresh topology and the worker gets the identity
//! with the salt of this session. The hotkey acts on the source of the current mode; a refusal never switches the mode or the selection. The event log
//! holds counts, states and handles, never monitor names, device paths or EDID data. Accessibility ids (`mf.rec.*`) do not depend on the shown text.

#[cfg(not(test))]
use std::io::BufRead;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ChildStdin;
#[cfg(not(test))]
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(test))]
use std::sync::mpsc::SyncSender;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::{Duration, Instant};
use window_preview::sys::DwmBackend;
use window_preview::{
    PreviewController, PreviewState, PreviewTarget, Reason as PreviewReason, facts_token,
    panel_from_points,
};

use capture_win::monitor_list::{self, IdSalt, MonitorEntry, MonitorList, MonitorSys};
use capture_win::source_monitor;
use capture_win::window_list::{self, ListOptions, ListScope, WindowEntry};

/// How the list of windows is obtained (a function of the options).
type WindowProvider = Arc<dyn Fn(&ListOptions) -> Vec<WindowEntry> + Send + Sync>;

/// The product reads the windows of the session from the system; a build of the tests or of the evidence has no such call at all (Task 056).
#[cfg(not(test))]
fn default_window_provider() -> WindowProvider {
    Arc::new(window_list::list_windows)
}
#[cfg(test)]
fn default_window_provider() -> WindowProvider {
    crate::fictional::provider(Vec::new())
}
#[cfg(not(test))]
fn describe_window(
    scope: &ListScope,
    exclude: &[u32],
    pid: u32,
    hwnd: u64,
    created: u64,
) -> Option<WindowEntry> {
    window_list::describe(scope, exclude, pid, hwnd, created)
}
#[cfg(test)]
fn describe_window(
    scope: &ListScope,
    exclude: &[u32],
    pid: u32,
    hwnd: u64,
    created: u64,
) -> Option<WindowEntry> {
    crate::fictional::describe(scope, exclude, pid, hwnd, created)
}
#[cfg(not(test))]
fn default_monitors() -> Arc<dyn MonitorSys> {
    Arc::new(monitor_list::RealMonitors)
}
#[cfg(test)]
fn default_monitors() -> Arc<dyn MonitorSys> {
    Arc::new(crate::fictional::FictionalMonitors)
}
use eframe::egui;
use localization::{Msg, t};
use recording_core::source::{Availability, MonitorIdentity, WindowIdentity};

use crate::ui_text;

/// What the recorder records: one window or one monitor (games: Phase 06-J).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceMode {
    Window,
    Monitor,
}

impl SourceMode {
    fn key(self) -> &'static str {
        match self {
            SourceMode::Window => "window",
            SourceMode::Monitor => "monitor",
        }
    }
}

/// What a running session records (a copy taken when it started).
#[derive(Debug, Clone)]
enum RecTarget {
    Window(WindowEntry),
    Monitor(MonitorEntry),
}

impl RecTarget {
    fn label(&self) -> Msg {
        match self {
            RecTarget::Window(w) => Msg::new("rec.target.window")
                .text("title", w.title.clone())
                .text("app", w.app.clone()),
            RecTarget::Monitor(m) => {
                Msg::new("rec.target.monitor").sub("name", ui_text::monitor_name(m))
            }
        }
    }
    fn distinguisher(&self) -> Msg {
        match self {
            RecTarget::Window(w) => {
                Msg::new("rec.target.window-detail").sub("detail", ui_text::window_distinguisher(w))
            }
            RecTarget::Monitor(m) => Msg::new("rec.target.monitor-detail")
                .sub("detail", ui_text::monitor_distinguisher(m)),
        }
    }
}

/// Sets the accessibility id of a widget (UI Automation `AutomationId`): stable, independent of the shown text.
fn a11y_id(ui: &egui::Ui, r: &egui::Response, id: &str) {
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_author_id(id.to_string()));
}

/// True when the thumbnail must NOT be shown this frame (it is drawn by DWM above all egui content): the panel is not completely inside the visible area (scrolled
/// or clipped), an egui popup is open, or another egui layer (another window, a menu, a tooltip) lies over one of five points of the panel. Pure: the layer lookup
/// is passed in, so every case is testable without a window.
fn preview_hidden(
    clip: egui::Rect,
    rect: egui::Rect,
    popup_open: bool,
    own: egui::LayerId,
    layer_at: impl Fn(egui::Pos2) -> Option<egui::LayerId>,
) -> bool {
    if !clip.contains_rect(rect) || popup_open {
        return true;
    }
    [
        rect.center(),
        rect.left_top() + egui::vec2(2.0, 2.0),
        rect.right_top() + egui::vec2(-2.0, 2.0),
        rect.left_bottom() + egui::vec2(2.0, -2.0),
        rect.right_bottom() + egui::vec2(-2.0, -2.0),
    ]
    .iter()
    .any(|p| layer_at(*p).is_some_and(|l| l != own))
}

/// The live identity facts of a window for the preview (REQ-PRV-04): a token of its class and of its process image, built with the SAME functions the
/// window list used when it described the window, so the comparison with the chosen identity is like for like. `None` when either cannot be read.
fn preview_facts(hwnd: u64, pid: u32, process_start: Option<u64>) -> Option<u64> {
    use std::cell::RefCell;
    thread_local! {
        /// The image token of the last process looked at, keyed by (pid, creation time): a process keeps its image for life, so the expensive part (opening the
        /// process and reading its image path) is done once per process, not on every frame.
        static IMAGE: RefCell<Option<(u32, u64, String)>> = const { RefCell::new(None) };
    }
    let class = capture_win::identity::class_name(hwnd);
    let image = IMAGE.with(|c| {
        // without a readable creation time nothing is cached: the process cannot be told apart from a later one with the same id
        if let Some(created) = process_start
            && let Some((p, cr, tok)) = c.borrow().as_ref()
            && *p == pid
            && *cr == created
        {
            return Some(tok.clone());
        }
        let tok = capture_win::identity::image_path(pid)
            .map(|p| capture_win::identity::image_token(&p))?;
        if let Some(created) = process_start {
            *c.borrow_mut() = Some((pid, created, tok.clone()));
        }
        Some(tok)
    })?;
    let token = facts_token(&class, &image);
    (token != 0).then_some(token)
}

/// The state of the preview as a stable word for the event log (no window title, no picture).
fn preview_state_name(s: PreviewState) -> &'static str {
    match s {
        PreviewState::Idle => "idle",
        PreviewState::Showing { .. } => "showing",
        PreviewState::Unavailable(PreviewReason::SourceClosed) => "closed",
        PreviewState::Unavailable(PreviewReason::Minimized) => "minimized",
        PreviewState::Unavailable(PreviewReason::Protected) => "protected",
        PreviewState::Unavailable(PreviewReason::NotAvailable) => "failed",
        PreviewState::Unavailable(PreviewReason::TooSmall) => "small",
        PreviewState::Unavailable(PreviewReason::Unconfirmed) => "unconfirmed",
    }
}

/// The size of the preview panel in points (REQ-PRV-01; the hover preview of REQ-PRV-03 is not part of v1, ADR 0073).
/// The largest width of the preview panel of the picker (points).
const PREVIEW_MAX_W: f32 = 480.0;
/// The longest recording the picker starts (the authorised limit of the recording worker).
pub const MAX_SECONDS: u64 = 300;
/// How long a lost window may stay away before the recording ends (short minimisation resumes, longer ends it; ADR 0066).
pub const GRACE_MS: u64 = 5000;
/// At most this many lines of the worker are kept for display.
const MAX_WORKER_LINES: usize = 64;
/// At most this many events are written to the event log of one run.
const MAX_LOG_EVENTS: usize = 20_000;
/// The shortest time between two accepted hotkey commands (a burst of `WM_HOTKEY` is one command).
pub const HOTKEY_MIN_INTERVAL: Duration = Duration::from_millis(500);

/// What the bar of the application needs to know about a recording in progress (Task 056).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecActivity {
    /// [`RecState::key`] of the state (`starting`, `encoder-init`, `recording`, `source-lost`, `stopping`).
    pub state_key: &'static str,
    /// A stop can still be requested (it cannot while the recording is already stopping).
    pub can_stop: bool,
}

/// What the user asks the recorder to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecCommand {
    Start,
    Stop,
    /// Start when nothing is recorded, stop when a recording runs (the hotkey).
    Toggle,
}

/// Where a command came from (event log; the hotkey gets the burst protection and a visible refusal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandOrigin {
    Button,
    Hotkey,
}

impl CommandOrigin {
    fn key(self) -> &'static str {
        match self {
            CommandOrigin::Button => "button",
            CommandOrigin::Hotkey => "hotkey",
        }
    }
}

/// What a command did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandOutcome {
    /// The worker was started (the state is "Uruchamianie…" until the first picture).
    Started,
    StopRequested,
    /// Not started: the reason (a message, rendered in the interface language when shown; also shown as the state).
    Refused(Msg),
    /// Nothing done: why.
    Ignored(&'static str),
}

impl CommandOutcome {
    fn key(&self) -> &'static str {
        match self {
            CommandOutcome::Started => "started",
            CommandOutcome::StopRequested => "stop-requested",
            CommandOutcome::Refused(_) => "refused",
            CommandOutcome::Ignored(w) => w,
        }
    }
}

/// Configuration from the command line.
#[derive(Debug, Clone)]
pub struct RecorderConfig {
    /// `mf-rec-worker.exe` (`--rec-worker`, default: next to this program).
    pub worker: Option<PathBuf>,
    /// `ffmpeg.exe` of the encoder helper (`--rec-ffmpeg`).
    pub ffmpeg: Option<PathBuf>,
    /// Folder of new recordings (`--rec-out`, default `<data>/recordings`).
    pub out_root: PathBuf,
    /// `--rec-scope own:<pid>:<created>[+...]` (test mode) or `session` (default).
    pub scope: Result<ListScope, String>,
    /// `--rec-event-log FILE`: JSON lines of states and worker lines, no titles.
    pub event_log: Option<PathBuf>,
    /// `--rec-seconds` (1..=300, default 300).
    pub seconds: u64,
    /// `--rec-encoder` passed to the worker (default: the worker's own).
    pub encoder: Option<String>,
    /// `--rec-fps` (default 30).
    pub fps: u32,
}

/// What the recording is doing, as shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecState {
    Idle,
    /// The source is being prepared: the worker starts, authorises and opens the source; no picture has arrived yet.
    Starting,
    /// The source delivered and the priming picture went to the encoder, which is opening (it needs that picture to open). Nothing is recorded yet; there
    /// is no user action between this and `Recording` ("ready" is an internal moment, ADR 0071).
    EncoderInit,
    /// The common time axis is published (the worker's `RECORDING` line): the engine keeps content against it. Never shown for the first picture alone.
    Recording,
    /// The source is lost; the worker waits up to the grace period and records nothing else.
    SourceLost {
        rejected_return: bool,
    },
    Stopping,
    /// Not started: the reason (a message) and the worker's detail (diagnostic text, shown as it is).
    Refused {
        why: Msg,
        detail: String,
    },
    Ended {
        summary: Msg,
        ok: bool,
    },
}

impl RecState {
    /// The stable short name of the state (event log, accessibility text).
    pub fn key(&self) -> &'static str {
        match self {
            RecState::Idle => "idle",
            RecState::Starting => "starting",
            RecState::EncoderInit => "encoder-init",
            RecState::Recording => "recording",
            RecState::SourceLost { .. } => "source-lost",
            RecState::Stopping => "stopping",
            RecState::Refused { .. } => "refused",
            RecState::Ended { .. } => "ended",
        }
    }
}

/// What the hotkey (a toggle) does in a state: nothing, a stop, or a start of the source the user chose (never another one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToggleAction {
    Ignore,
    Stop,
    Start,
}

/// What the hotkey (a toggle) does (Task 041, session 6, A4). Four things are told apart, all through the one command path of buttons and hotkeys:
///  * a deliberate press during the preparation (source or encoder, until the time axis exists; also when the source is lost meanwhile)
///    CANCELS it - the same Stop as the button, never a start of anything;
///  * a repeat of the press that started the session (auto-repeat, contact bounce) is not told apart here but earlier, by [`HOTKEY_MIN_INTERVAL`]
///    in `command_inner` (and the registration has no auto-repeat), so a cancelling press needs to come later than that;
///  * a press while the session is already stopping, or a refusal whose worker has not exited, changes nothing (a toggle must not hide the reason);
///  * a press right after a session ended (`just_ended`: a late event, e.g. after the loss of the source, or the second press of a cancel) is ignored:
///    it must not start a capture by itself. Without a session a toggle STARTS the source the user chose (a stale or missing choice is refused by the
///    start); it never picks another source.
fn toggle_action(state: &RecState, has_session: bool, just_ended: bool) -> ToggleAction {
    match (state, has_session) {
        (RecState::Stopping, _) | (RecState::Refused { .. }, true) => ToggleAction::Ignore,
        // a transition state without a session cannot be told what to stop or start: nothing (never a start from a half-known state)
        (RecState::Starting | RecState::EncoderInit, false) => ToggleAction::Ignore,
        (_, true) => ToggleAction::Stop,
        (_, false) if just_ended => ToggleAction::Ignore,
        (_, false) => ToggleAction::Start,
    }
}

/// How a finished session is described (pure, so every outcome is testable): a stop before the common time axis existed (`!startup_done`) is a cancelled
/// start, never "finished (stopped by the user)": the worker may have kept a file of the single priming picture, which is not a recording and is never
/// presented as one (it is not deleted either: nothing valid is removed automatically).
fn end_summary(
    end_reason: Option<&str>,
    code: Option<i32>,
    startup_done: bool,
    is_window: bool,
    grace_s: i64,
    file: String,
) -> (Msg, bool) {
    match (end_reason, code) {
        // any exit code: a stop before the first picture ends the worker with 1 (nothing was written), after the priming picture with 0 - both are a cancelled start
        (Some("UserRequest"), _) if !startup_done => (Msg::new("rec.ended.cancelled"), false),
        (Some("UserRequest"), Some(0)) => (Msg::new("rec.ended.user").text("file", file), true),
        (Some("SourceGone"), _) => (
            if is_window {
                Msg::new("rec.ended.window-gone")
            } else {
                Msg::new("rec.ended.monitor-gone")
            }
            .num("secs", grace_s)
            .text("file", file),
            false,
        ),
        // the time axis never existed (the encoder failed, hung or was ended while preparing): nothing was recorded - never "Recording finished" (review D1, session 5)
        (Some(r), _) if !startup_done => {
            (Msg::new("rec.ended.start-failed").text("reason", r), false)
        }
        (Some(r), _) => (
            Msg::new("rec.ended.error")
                .text("reason", r)
                .text("file", file),
            false,
        ),
        (None, c) => (
            Msg::new("rec.ended.unexpected")
                .text("code", c.map_or("?".to_string(), |c| c.to_string())),
            false,
        ),
    }
}

/// True when the worker line is exactly the word, or the word followed by a space and its arguments (not a longer word that merely starts with it).
fn line_is(l: &str, word: &str) -> bool {
    l.strip_prefix(word)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

enum WorkerMsg {
    #[cfg_attr(
        test,
        allow(
            dead_code,
            reason = "no worker process is ever started in the in-memory and evidence builds"
        )
    )]
    Line(String),
    Exited(Option<i32>),
}

struct Session {
    stdin: Option<ChildStdin>,
    rx: Receiver<WorkerMsg>,
    /// Keeps the worker inside a Job object that kills it when this program ends.
    _job: proc_job::Job,
    /// What is recorded: a copy taken when the recording started (the list may change meanwhile).
    target: RecTarget,
    out_dir: PathBuf,
    started: Instant,
    /// When the worker's `RECORDING` line arrived (the time axis was published); `None` while the session has not recorded.
    recording_at: Option<Instant>,
    end_reason: Option<String>,
    exited: bool,
    /// Lines of the worker dropped because the UI did not take them in time (the reader never blocks the worker; review A5).
    dropped: Arc<AtomicU64>,
}

/// See [`Recorder::run_stand_in_for_test`].
#[cfg(test)]
pub(crate) struct StandIn {
    /// Kept open: a closed channel would read as "the worker ended".
    _lines: std::sync::mpsc::SyncSender<WorkerMsg>,
    out: std::process::ChildStdout,
    child: std::process::Child,
}

#[cfg(test)]
impl StandIn {
    /// Everything the stand-in was told, read after its input was closed (only after a Stop: before that it would wait).
    pub(crate) fn told(mut self) -> String {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut self.out, &mut text).expect("stand-in output");
        self.child.wait().expect("stand-in exit");
        text
    }

    pub(crate) fn input_is_closed(rec: &Recorder) -> bool {
        rec.session.as_ref().is_some_and(|s| s.stdin.is_none())
    }
}

/// The window picker.
pub struct Recorder {
    cfg: RecorderConfig,
    open: bool,
    entries: Vec<WindowEntry>,
    textures: Vec<Option<egui::TextureHandle>>,
    /// A new list is wanted (the window was opened, "Odśwież" or a stale choice).
    refresh_pending: bool,
    /// The list being built on its own thread (never on the UI thread: up to 256 windows with icon requests of up to 50 ms each; review A2).
    listing: Option<Receiver<Vec<WindowEntry>>>,
    selected: Option<WindowIdentity>,
    notice: Option<Msg>,
    state: RecState,
    /// The worker said `RECORDING` in this session (stays true when the source is lost afterwards): a stop before it is a cancelled start, not a recording.
    startup_done: bool,
    /// The worker reported the first picture / the encoder start (`CAPTURING`, `ENCODER-INIT`) in this session: a source that returns during the preparation goes
    /// back to the state this implies (not to "encoder is opening" when no picture has arrived yet).
    first_picture_seen: bool,
    session: Option<Session>,
    worker_lines: Vec<String>,
    log: Option<std::fs::File>,
    log_events: usize,
    t0: Instant,
    run_no: u32,
    /// The last accepted hotkey command (burst protection).
    last_hotkey: Option<Instant>,
    /// When the last session ended (the worker exited): a toggle right after it is a late event, never a start (A4, Task 041).
    ended_at: Option<Instant>,
    /// Task 036: the source mode, the monitor list of the last reading and the user's monitor choice.
    mode: SourceMode,
    monitors: Vec<MonitorEntry>,
    monitor_problem: Option<String>,
    monitor_listing: Option<Receiver<MonitorList>>,
    monitor_selected: Option<MonitorIdentity>,
    /// The salt of the monitor identities of this session (passed to the worker; tokens of other sessions never compare).
    salt: IdSalt,
    /// Where the topology comes from (the real one; tests give a fixed one).
    monitor_sys: Arc<dyn MonitorSys>,
    /// Where the list of windows comes from: the system in the product; in the tests and the evidence build only the fictional session (Task 056).
    window_provider: WindowProvider,
    /// Task 044: the handle of the application's own main window (where the thumbnail is drawn) and the single preview controller.
    native_hwnd: Option<u64>,
    preview: Option<PreviewController<DwmBackend>>,
    /// The last preview state written to the event log (only changes are logged; never a title or a picture).
    preview_logged: Option<&'static str>,
}

impl Recorder {
    /// The textures of the window previews this panel owns (provenance gate of the evidence images).
    /// A running session with a stand-in process in place of the worker (057F): `findstr` repeats what it is told, so a test reads back the STOP that
    /// really arrived through the pipe. The list of windows must have arrived (the first entry is the target).
    #[cfg(test)]
    pub(crate) fn run_stand_in_for_test(&mut self) -> StandIn {
        let job = proc_job::Job::new_kill_on_close().expect("job object");
        let mut cmd = std::process::Command::new("findstr.exe");
        cmd.arg("^")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        let mut child = proc_job::spawn_in_job(&job, &mut cmd).expect("stand-in process");
        let (tx, rx) = sync_channel(8);
        let out = child.stdout.take().expect("stand-in output");
        self.session = Some(Session {
            stdin: child.stdin.take(),
            rx,
            _job: job,
            target: RecTarget::Window(self.entries.first().expect("a listed window").clone()),
            out_dir: self.cfg.out_root.join("stand-in"),
            started: Instant::now(),
            recording_at: Some(Instant::now()),
            end_reason: None,
            exited: false,
            dropped: Arc::new(AtomicU64::new(0)),
        });
        self.state = RecState::Recording;
        StandIn {
            _lines: tx,
            out,
            child,
        }
    }

    #[cfg(test)]
    pub(crate) fn texture_ids_for_test(&self) -> Vec<egui::TextureId> {
        self.textures
            .iter()
            .flatten()
            .map(egui::TextureHandle::id)
            .collect()
    }

    pub fn new(cfg: RecorderConfig) -> Self {
        let log = cfg.event_log.as_ref().and_then(|p| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .ok()
        });
        Recorder {
            cfg,
            open: false,
            entries: Vec::new(),
            textures: Vec::new(),
            refresh_pending: false,
            listing: None,
            selected: None,
            notice: None,
            state: RecState::Idle,
            startup_done: false,
            first_picture_seen: false,
            session: None,
            worker_lines: Vec::new(),
            log,
            log_events: 0,
            t0: Instant::now(),
            run_no: 0,
            last_hotkey: None,
            ended_at: None,
            mode: SourceMode::Window,
            monitors: Vec::new(),
            monitor_problem: None,
            monitor_listing: None,
            monitor_selected: None,
            native_hwnd: None,
            preview: None,
            preview_logged: None,
            salt: IdSalt::fresh(),
            monitor_sys: default_monitors(),
            window_provider: default_window_provider(),
        }
    }

    /// The negative test of the evidence gate replaces the provider by one that lists a foreign identifier.
    #[cfg(test)]
    pub fn set_window_provider_for_test(&mut self, p: WindowProvider) {
        self.window_provider = p;
    }

    /// Switches the source mode (never while a recording runs; it starts nothing and keeps the choice of each mode).
    fn set_mode(&mut self, m: SourceMode, ctx: &egui::Context) {
        if m == self.mode || self.session.is_some() {
            return;
        }
        self.mode = m;
        self.notice = None;
        self.event("mode", &format!("\"mode\":\"{}\"", m.key()));
        self.refresh(ctx);
    }

    /// Reads the monitor list on its own thread (metadata only; at most one reading at a time).
    fn refresh_monitors(&mut self, ctx: &egui::Context) {
        if self.monitor_listing.is_some() {
            self.refresh_pending = true;
            return;
        }
        let (tx, rx) = sync_channel(1);
        let repaint = ctx.clone();
        let sys = Arc::clone(&self.monitor_sys);
        let salt = self.salt;
        std::thread::spawn(move || {
            let _ = tx.send(monitor_list::list_monitors(sys.as_ref(), salt));
            repaint.request_repaint();
        });
        self.monitor_listing = Some(rx);
    }

    /// Applies a finished monitor list; a choice that is not listed with the identical identity is dropped (never moved to another monitor).
    fn take_monitors(&mut self) {
        let Some(rx) = &self.monitor_listing else {
            return;
        };
        let list = match rx.try_recv() {
            Ok(l) => l,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => MonitorList::default(),
        };
        self.monitor_listing = None;
        self.monitors = list.entries;
        self.monitor_problem = list.problem;
        if let Some(sel) = &self.monitor_selected
            && !self.monitors.iter().any(|e| e.identity == *sel)
        {
            self.monitor_selected = None;
            self.notice = Some(Msg::new("rec.notice.monitor-dropped"));
            self.event("selection-dropped", "\"why\":\"monitor-not-listed\"");
        }
        let available = self
            .monitors
            .iter()
            .filter(|e| e.availability == Availability::Available)
            .count();
        self.event(
            "monitor-list",
            &format!(
                "\"entries\":{},\"available\":{available},\"problem\":{}",
                self.monitors.len(),
                self.monitor_problem.is_some()
            ),
        );
    }

    fn selected_monitor(&self) -> Option<&MonitorEntry> {
        let sel = self.monitor_selected.as_ref()?;
        self.monitors.iter().find(|e| e.identity == *sel)
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.event("window", &format!("\"open\":{}", self.open));
        if self.open {
            self.refresh_pending = true;
        }
    }

    /// An event of another part of the window (hotkeys) in the same event log; the fields are JSON members without titles or key presses.
    pub fn log_event(&mut self, kind: &str, fields: &str) {
        self.event(kind, fields);
    }

    /// The one action contract of the buttons and the hotkey (ADR 0067 §6). Every start goes through [`Recorder::start_blocker`] and
    /// [`Recorder::start`] (fresh description of the chosen window, the worker with the selection policy, identity proof and one-time grant).
    pub fn command(
        &mut self,
        cmd: RecCommand,
        origin: CommandOrigin,
        ctx: &egui::Context,
    ) -> CommandOutcome {
        let outcome = self.command_inner(cmd, origin, ctx);
        let c = match cmd {
            RecCommand::Start => "start",
            RecCommand::Stop => "stop",
            RecCommand::Toggle => "toggle",
        };
        self.event(
            "command",
            &format!(
                "\"cmd\":\"{c}\",\"origin\":\"{}\",\"outcome\":\"{}\"",
                origin.key(),
                outcome.key()
            ),
        );
        outcome
    }

    fn command_inner(
        &mut self,
        cmd: RecCommand,
        origin: CommandOrigin,
        ctx: &egui::Context,
    ) -> CommandOutcome {
        if origin == CommandOrigin::Hotkey
            && self
                .last_hotkey
                .is_some_and(|t| t.elapsed() < HOTKEY_MIN_INTERVAL)
        {
            return CommandOutcome::Ignored("ignored-burst");
        }
        let resolved = match cmd {
            RecCommand::Toggle => {
                match toggle_action(
                    &self.state,
                    self.session.is_some(),
                    self.ended_at
                        .is_some_and(|t| t.elapsed() < HOTKEY_MIN_INTERVAL),
                ) {
                    ToggleAction::Ignore => return CommandOutcome::Ignored("ignored-transition"),
                    ToggleAction::Stop => RecCommand::Stop,
                    ToggleAction::Start => RecCommand::Start,
                }
            }
            c => c,
        };
        if origin == CommandOrigin::Hotkey {
            self.last_hotkey = Some(Instant::now());
        }
        match resolved {
            RecCommand::Stop => {
                if self.session.as_ref().is_some_and(|s| s.stdin.is_some()) {
                    self.stop();
                    CommandOutcome::StopRequested
                } else {
                    CommandOutcome::Ignored("ignored-no-recording")
                }
            }
            _ => {
                if let Some(why) = self.start_blocker() {
                    if origin == CommandOrigin::Hotkey {
                        // the reason must be visible: the window opens (nothing else is chosen, nothing starts)
                        self.set_state(RecState::Refused {
                            why: Msg::new("rec.refused.hotkey").sub("why", why.clone()),
                            detail: String::new(),
                        });
                        if !self.open {
                            self.toggle();
                        }
                    }
                    return CommandOutcome::Refused(why);
                }
                self.start(ctx);
                match &self.state {
                    RecState::Starting => CommandOutcome::Started,
                    RecState::Refused { why, .. } => {
                        let why = why.clone();
                        if origin == CommandOrigin::Hotkey && !self.open {
                            self.toggle();
                        }
                        CommandOutcome::Refused(why)
                    }
                    _ => CommandOutcome::Refused(Msg::new("rec.refused.not-started")),
                }
            }
        }
    }

    /// One JSON line of the event log (no titles, no icons, no paths).
    fn event(&mut self, kind: &str, fields: &str) {
        let Some(f) = self.log.as_mut() else { return };
        if self.log_events >= MAX_LOG_EVENTS {
            return;
        }
        self.log_events += 1;
        let ms = self.t0.elapsed().as_millis();
        let sep = if fields.is_empty() { "" } else { "," };
        let _ = writeln!(f, "{{\"t_ms\":{ms},\"event\":\"{kind}\"{sep}{fields}}}");
    }

    fn set_state(&mut self, s: RecState) {
        if s != self.state {
            let key = s.key();
            self.state = s;
            self.event("ui-state", &format!("\"state\":\"{key}\""));
        }
    }

    fn list_options(&self) -> Option<ListOptions> {
        let scope = self.cfg.scope.clone().ok()?;
        Some(ListOptions {
            scope,
            exclude_pids: vec![std::process::id()],
            icons: true,
        })
    }

    /// Starts building the list on its own thread (at most one at a time); [`Recorder::take_list`] applies it.
    fn refresh(&mut self, ctx: &egui::Context) {
        self.refresh_pending = false;
        if self.mode == SourceMode::Monitor {
            self.refresh_monitors(ctx);
            return;
        }
        if self.listing.is_some() {
            self.refresh_pending = true; // one more after the running one
            return;
        }
        let Some(opt) = self.list_options() else {
            self.entries.clear();
            self.textures.clear();
            return;
        };
        let (tx, rx) = sync_channel(1);
        let repaint = ctx.clone();
        let provider = Arc::clone(&self.window_provider);
        std::thread::spawn(move || {
            let _ = tx.send(provider(&opt));
            repaint.request_repaint();
        });
        self.listing = Some(rx);
    }

    /// Applies a finished list (UI thread: textures of at most 256 small icons).
    fn take_list(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.listing else { return };
        let entries = match rx.try_recv() {
            Ok(e) => e,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Vec::new(),
        };
        self.listing = None;
        self.entries = entries;
        self.textures = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                e.icon.as_ref().map(|ic| {
                    let img = egui::ColorImage::from_rgba_unmultiplied(
                        [ic.w as usize, ic.h as usize],
                        &ic.rgba,
                    );
                    ctx.load_texture(format!("rec-icon-{i}"), img, egui::TextureOptions::LINEAR)
                })
            })
            .collect();
        // a choice whose window is no longer listed with the same identity is dropped (never moved to another window)
        if let Some(sel) = &self.selected
            && !self.entries.iter().any(|e| e.identity == *sel)
        {
            self.selected = None;
            self.notice = Some(Msg::new("rec.notice.window-dropped"));
            self.event("selection-dropped", "\"why\":\"not-listed\"");
        }
        let available = self
            .entries
            .iter()
            .filter(|e| e.availability == Availability::Available)
            .count();
        self.event(
            "list",
            &format!(
                "\"entries\":{},\"available\":{available}",
                self.entries.len()
            ),
        );
    }

    /// The native handle of the application's main window, where DWM draws the thumbnail (`None` = no Win32 handle: the preview reports itself unavailable).
    pub fn set_native_window(&mut self, hwnd: Option<u64>) {
        if self.native_hwnd != hwnd {
            self.preview = None;
            self.native_hwnd = hwnd;
        }
    }

    /// Releases the thumbnail (the picker is closed, the mode changed or the panel is not fully visible). The selection stays.
    fn release_preview(&mut self) {
        if let Some(p) = self.preview.as_mut() {
            p.close_panel();
        }
    }

    /// Drives the single preview controller for this frame. The panel rectangle goes to DWM in physical pixels of the main window.
    /// The second value is `true` when a selected window is only HIDDEN for this frame (popup open, panel covered or clipped): that is not "nothing selected".
    fn update_preview(&mut self, ui: &egui::Ui, rect: egui::Rect) -> (PreviewState, bool) {
        let target = self.selected.as_ref().map(|s| PreviewTarget {
            hwnd: s.binding.hwnd,
            pid: s.binding.pid,
            created: s.binding.created,
            facts: facts_token(&s.class, &s.token),
        });
        let Some(dest) = self.native_hwnd else {
            let s = if target.is_some() {
                PreviewState::Unavailable(PreviewReason::NotAvailable)
            } else {
                PreviewState::Idle
            };
            return (s, false);
        };
        let ctrl = self.preview.get_or_insert_with(|| {
            PreviewController::new(DwmBackend::with_facts_provider(preview_facts), dest)
        });
        ctrl.select(target);
        // DWM draws ABOVE the window content, so the thumbnail is shown only while the panel is completely visible and nothing of egui could be covered by it
        let own = ui.layer_id();
        let ctx = ui.ctx().clone();
        let hidden = preview_hidden(
            ui.clip_rect(),
            rect,
            egui::Popup::is_any_open(&ctx),
            own,
            |p| ctx.layer_id_at(p),
        );
        if hidden {
            ctrl.close_panel();
            return (ctrl.state(), target.is_some());
        }
        let state = ctrl.frame(panel_from_points(
            (rect.min.x, rect.min.y),
            (rect.max.x, rect.max.y),
            ui.ctx().pixels_per_point(),
        ));
        (state, false)
    }

    /// The preview panel of the picker (REQ-PRV-01..04): a fixed 320 x 180 area; DWM draws the thumbnail inside it, egui draws the frame and the reason when
    /// there is nothing to show. Nothing is read back from the picture and nothing is written anywhere.
    fn preview_panel(&mut self, ui: &mut egui::Ui, avail_w: f32, max_h: f32) {
        ui.label(t("rec.preview.title"));
        // 057: proportional (16:9) in the space the screen gives it, never larger than `PREVIEW_MAX_W`; DWM draws one thumbnail of this size (the cost of the
        // larger panel is not measured yet: L-366)
        let w = avail_w
            .min(PREVIEW_MAX_W)
            .min(max_h * 16.0 / 9.0)
            .max(160.0_f32.min(avail_w));
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(w, w * 9.0 / 16.0), egui::Sense::hover());
        let (state, paused) = self.update_preview(ui, rect);
        let name = if paused {
            "paused"
        } else {
            preview_state_name(state)
        };
        if self.preview_logged != Some(name) {
            self.preview_logged = Some(name);
            self.event("preview", &format!("\"state\":\"{name}\""));
        }
        ui.painter()
            .rect_filled(rect, 2.0, egui::Color32::from_gray(20));
        ui.painter().rect_stroke(
            rect,
            2.0,
            egui::Stroke::new(1.0, egui::Color32::from_gray(90)),
            egui::StrokeKind::Inside,
        );
        let key = match state {
            PreviewState::Showing { .. } => None,
            PreviewState::Idle if paused => Some("rec.preview.paused"),
            PreviewState::Idle => Some("rec.preview.idle"),
            PreviewState::Unavailable(PreviewReason::SourceClosed) => Some("rec.preview.closed"),
            PreviewState::Unavailable(PreviewReason::Minimized) => Some("rec.preview.minimized"),
            PreviewState::Unavailable(PreviewReason::Protected) => Some("rec.preview.protected"),
            PreviewState::Unavailable(PreviewReason::NotAvailable) => Some("rec.preview.failed"),
            PreviewState::Unavailable(PreviewReason::TooSmall) => Some("rec.preview.small"),
            PreviewState::Unavailable(PreviewReason::Unconfirmed) => {
                Some("rec.preview.unconfirmed")
            }
        };
        if let Some(k) = key {
            // the reason wraps inside the panel (the panel may be narrow in a small window)
            let galley = ui.painter().layout(
                t(k),
                egui::FontId::proportional(13.0),
                egui::Color32::from_gray(190),
                (rect.width() - 16.0).max(40.0),
            );
            ui.painter().galley(
                rect.center() - galley.size() / 2.0,
                galley,
                egui::Color32::from_gray(190),
            );
        }
        let state_text = key.map_or_else(|| self.selected_title(), t);
        let label = Msg::new("rec.preview.a11y")
            .text("state", state_text)
            .render();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &label));
        a11y_id(ui, &resp, "mf.rec.preview");
        // the source may close, be restored from minimized or recover without any input in this window: while a window is selected (and not gone for good),
        // look again twice a second
        if self.selected.is_some()
            && !matches!(
                state,
                PreviewState::Unavailable(PreviewReason::SourceClosed)
            )
        {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
    }

    fn selected_title(&self) -> String {
        self.selected_entry()
            .map(|e| e.title.clone())
            .unwrap_or_default()
    }

    fn selected_entry(&self) -> Option<&WindowEntry> {
        let sel = self.selected.as_ref()?;
        self.entries.iter().find(|e| e.identity == *sel)
    }

    fn worker_path(&self) -> Option<PathBuf> {
        self.cfg.worker.clone().or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("mf-rec-worker.exe")))
        })
    }

    /// Why "Rozpocznij nagrywanie" is not possible now (`None` = it is).
    fn start_blocker(&self) -> Option<Msg> {
        if self.session.is_some() {
            return Some(Msg::new("rec.blocker.recording"));
        }
        if self.mode == SourceMode::Monitor {
            let Some(e) = self.selected_monitor() else {
                return Some(Msg::new("rec.blocker.choose-monitor"));
            };
            match &e.availability {
                Availability::Available => {}
                Availability::Hidden(w) | Availability::Unsupported(w) | Availability::Gone(w) => {
                    return Some(
                        Msg::new("rec.blocker.monitor-unavailable").sub("why", ui_text::reason(w)),
                    );
                }
            }
            if !source_monitor::live_monitor_capture_released() {
                return Some(Msg::new("rec.blocker.monitor-blocked"));
            }
        } else {
            let Some(e) = self.selected_entry() else {
                return Some(Msg::new("rec.blocker.choose-window"));
            };
            match &e.availability {
                Availability::Available => {}
                Availability::Hidden(w) | Availability::Unsupported(w) | Availability::Gone(w) => {
                    return Some(
                        Msg::new("rec.blocker.window-unavailable").sub("why", ui_text::reason(w)),
                    );
                }
            }
        }
        if self.cfg.ffmpeg.as_ref().is_none_or(|p| !p.is_file()) {
            return Some(Msg::new("rec.blocker.no-ffmpeg"));
        }
        if self.worker_path().is_none_or(|p| !p.is_file()) {
            return Some(Msg::new("rec.blocker.no-worker"));
        }
        None
    }

    fn start(&mut self, ctx: &egui::Context) {
        match self.mode {
            SourceMode::Window => self.start_window(ctx),
            SourceMode::Monitor => self.start_monitor(ctx),
        }
    }

    /// A new folder for one recording (`None`: refused, the reason is shown).
    fn new_out_dir(&mut self) -> Option<PathBuf> {
        self.run_no += 1;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let out_dir = self
            .cfg
            .out_root
            .join(format!("rec-{stamp}-{}", self.run_no));
        if let Err(e) = std::fs::create_dir_all(&self.cfg.out_root) {
            self.set_state(RecState::Refused {
                why: Msg::new("rec.refused.out-folder"),
                detail: e.to_string(),
            });
            return None;
        }
        Some(out_dir)
    }

    /// Task 036: the start of a monitor recording. Behind the block only (the blocker refused already; checked here again). The choice is verified
    /// against a fresh topology - a disconnected, changed or re-arranged monitor is refused, never replaced - and the worker gets exactly that
    /// identity, its explicit confirmation and the salt of this session; the worker's policy and backend verify it again.
    fn start_monitor(&mut self, ctx: &egui::Context) {
        let Some(sel) = self.monitor_selected.clone() else {
            return;
        };
        self.event(
            "start-requested",
            &format!("\"mode\":\"monitor\",\"hmonitor\":{}", sel.hmonitor),
        );
        if !source_monitor::live_monitor_capture_released() {
            self.set_state(RecState::Refused {
                why: Msg::new("rec.blocker.monitor-blocked"),
                detail: source_monitor::BLOCKED_REASON.into(),
            });
            return;
        }
        let fresh = match monitor_list::verify(self.monitor_sys.as_ref(), self.salt, &sel) {
            Ok(e) => e,
            Err(stale) => {
                self.monitor_selected = None;
                self.set_state(RecState::Refused {
                    why: Msg::new("rec.refused.stale-monitor"),
                    detail: stale.to_string(),
                });
                self.event("stale-selection", "\"mode\":\"monitor\"");
                self.refresh(ctx);
                return;
            }
        };
        let (Some(ffmpeg), Some(worker)) = (self.cfg.ffmpeg.clone(), self.worker_path()) else {
            return;
        };
        let Some(out_dir) = self.new_out_dir() else {
            return;
        };
        let id = monitor_list::identity_arg(&sel);
        let mut args: Vec<String> = vec![
            "--ffmpeg".into(),
            ffmpeg.display().to_string(),
            "--out".into(),
            out_dir.display().to_string(),
            "--candidate".into(),
            format!("user-monitor:{id}"),
            "--select".into(),
            "0".into(),
            "--confirmed".into(),
            id,
            "--id-salt".into(),
            self.salt.to_arg(),
            "--seconds".into(),
            self.cfg.seconds.to_string(),
            "--fps".into(),
            self.cfg.fps.to_string(),
            "--grace-ms".into(),
            GRACE_MS.to_string(),
            "--session".into(),
            "monitor".into(),
        ];
        if let Some(enc) = &self.cfg.encoder {
            args.push("--encoder".into());
            args.push(enc.clone());
        }
        let ev = format!("\"mode\":\"monitor\",\"hmonitor\":{}", sel.hmonitor);
        self.launch(ctx, args, &worker, out_dir, RecTarget::Monitor(fresh), &ev);
    }

    fn start_window(&mut self, ctx: &egui::Context) {
        let Some(sel) = self.selected.clone() else {
            return;
        };
        self.event(
            "start-requested",
            &format!("\"pid\":{},\"hwnd\":{}", sel.binding.pid, sel.binding.hwnd),
        );
        // the choice is checked again right now: a closed, re-created or changed window is refused, never replaced by another one
        let Ok(scope) = self.cfg.scope.clone() else {
            return;
        };
        let now = describe_window(
            &scope,
            &[std::process::id()],
            sel.binding.pid,
            sel.binding.hwnd,
            sel.binding.created,
        );
        let fresh = match now {
            Some(e) if e.identity == sel && e.availability == Availability::Available => e,
            other => {
                let why = match other {
                    None => "rec.stale.closed",
                    Some(e) if e.identity != sel => "rec.stale.identity",
                    Some(_) => "rec.stale.unavailable",
                };
                self.selected = None;
                self.set_state(RecState::Refused {
                    why: Msg::new("rec.refused.stale-window").sub("why", Msg::new(why)),
                    detail: String::new(),
                });
                self.event("stale-selection", "");
                self.refresh(ctx);
                return;
            }
        };
        let (Some(ffmpeg), Some(worker)) = (self.cfg.ffmpeg.clone(), self.worker_path()) else {
            return;
        };
        let Some(out_dir) = self.new_out_dir() else {
            return;
        };
        let b = sel.binding;
        let mut args: Vec<String> = vec![
            "--ffmpeg".into(),
            ffmpeg.display().to_string(),
            "--out".into(),
            out_dir.display().to_string(),
            "--candidate".into(),
            format!("user-window:{}:{}:{}", b.pid, b.hwnd, b.created),
            "--select".into(),
            "0".into(),
            "--scope".into(),
            scope.to_arg(),
            "--confirmed".into(),
            window_list::identity_arg(&sel),
            "--seconds".into(),
            self.cfg.seconds.to_string(),
            "--fps".into(),
            self.cfg.fps.to_string(),
            "--grace-ms".into(),
            GRACE_MS.to_string(),
            "--session".into(),
            "window".into(),
        ];
        if let Some(enc) = &self.cfg.encoder {
            args.push("--encoder".into());
            args.push(enc.clone());
        }
        let ev = format!("\"pid\":{},\"hwnd\":{}", b.pid, b.hwnd);
        self.launch(ctx, args, &worker, out_dir, RecTarget::Window(fresh), &ev);
    }

    /// Task 056: the tests and the evidence build start no process at all (no worker, no capture): the state says so.
    #[cfg(test)]
    fn launch(
        &mut self,
        ctx: &egui::Context,
        args: Vec<String>,
        worker: &Path,
        out_dir: PathBuf,
        target: RecTarget,
        ev: &str,
    ) {
        let _ = (ctx, &args, worker, &out_dir, &target, ev);
        self.set_state(RecState::Refused {
            why: Msg::new("rec.refused.fictional"),
            detail: "no worker is started in this build".into(),
        });
    }

    /// Starts the recording worker for one prepared start (window or monitor) in a Job object and follows its lines.
    #[cfg(not(test))]
    fn launch(
        &mut self,
        ctx: &egui::Context,
        args: Vec<String>,
        worker: &Path,
        out_dir: PathBuf,
        target: RecTarget,
        ev: &str,
    ) {
        let job = match proc_job::Job::new_kill_on_close() {
            Ok(j) => j,
            Err(code) => {
                self.set_state(RecState::Refused {
                    why: Msg::new("rec.refused.job"),
                    detail: format!("job object: error {code}"),
                });
                return;
            }
        };
        let mut cmd = Command::new(worker);
        cmd.args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = match proc_job::spawn_in_job(&job, &mut cmd) {
            Ok(c) => c,
            Err(e) => {
                self.set_state(RecState::Refused {
                    why: Msg::new("rec.refused.spawn"),
                    detail: e,
                });
                return;
            }
        };
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let (tx, rx): (SyncSender<WorkerMsg>, Receiver<WorkerMsg>) = sync_channel(1024);
        let repaint = ctx.clone();
        let dropped = Arc::new(AtomicU64::new(0));
        let dropped_r = Arc::clone(&dropped);
        std::thread::spawn(move || {
            if let Some(out) = stdout {
                // bounded lines: the worker prints short status lines; anything longer is cut (on a character boundary). The reader never blocks: a
                // line the UI cannot take in time is counted and dropped, so the worker's output (and its recording thread) never waits for the UI.
                for line in std::io::BufReader::new(out).lines() {
                    let Ok(l) = line else { break };
                    let l: String = l.chars().take(4096).collect();
                    match tx.try_send(WorkerMsg::Line(l)) {
                        Ok(()) => {}
                        Err(std::sync::mpsc::TrySendError::Full(_)) => {
                            dropped_r.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(std::sync::mpsc::TrySendError::Disconnected(_)) => break,
                    }
                    repaint.request_repaint();
                }
            }
            let code = child.wait().ok().and_then(|s| s.code());
            let _ = tx.send(WorkerMsg::Exited(code));
            repaint.request_repaint();
        });
        self.worker_lines.clear();
        self.session = Some(Session {
            stdin,
            rx,
            _job: job,
            target,
            out_dir,
            started: Instant::now(),
            recording_at: None,
            end_reason: None,
            exited: false,
            dropped,
        });
        self.notice = None;
        self.startup_done = false;
        self.first_picture_seen = false;
        self.set_state(RecState::Starting);
        self.event("worker-started", ev);
    }

    fn stop(&mut self) {
        if let Some(s) = self.session.as_mut()
            && let Some(mut stdin) = s.stdin.take()
        {
            let _ = stdin.write_all(b"STOP\n");
            let _ = stdin.flush();
            drop(stdin);
            self.set_state(RecState::Stopping);
            self.event("stop-requested", "");
        }
    }

    /// Takes the worker's lines and turns them into the shown state (also called from `App::logic` while the window is hidden).
    pub fn pump(&mut self) {
        let mut msgs = Vec::new();
        if let Some(s) = self.session.as_mut() {
            loop {
                match s.rx.try_recv() {
                    Ok(m) => msgs.push(m),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        if !s.exited {
                            msgs.push(WorkerMsg::Exited(None));
                        }
                        break;
                    }
                }
            }
        }
        for m in msgs {
            match m {
                WorkerMsg::Line(l) => self.on_line(&l),
                WorkerMsg::Exited(code) => self.on_exit(code),
            }
        }
    }

    fn on_line(&mut self, l: &str) {
        // worker lines carry no titles (the worker never prints them); they are logged as they are
        self.event("worker", &format!("\"line\":{}", json_str(l)));
        if self.worker_lines.len() >= MAX_WORKER_LINES {
            self.worker_lines.remove(0);
        }
        self.worker_lines.push(l.chars().take(300).collect());
        let stopping = self.state == RecState::Stopping;
        if line_is(l, "CAPTURING") || line_is(l, "ENCODER-INIT") {
            // The source delivered its first picture / the priming picture is in the encoder's pipe: the encoder is OPENING. This is not recording
            // (before Task 041 this line set "recording": ADR 0071, L-261).
            self.first_picture_seen = true;
            if !stopping && self.state == RecState::Starting {
                self.set_state(RecState::EncoderInit);
            }
        } else if line_is(l, "ENCODER-READY") {
            // "ready" is internal and instantaneous (no user action, no state of its own): the recorder goes on to the time axis by itself
        } else if line_is(l, "RECORDING") {
            // The common time axis is published: content is kept against it from here. The only line that makes the state "recording".
            if let Some(s) = self.session.as_mut() {
                s.recording_at = Some(Instant::now());
            }
            self.startup_done = true;
            if !stopping && matches!(self.state, RecState::Starting | RecState::EncoderInit) {
                self.set_state(RecState::Recording);
            }
        } else if l == "STATE lost" {
            if !stopping {
                self.set_state(RecState::SourceLost {
                    rejected_return: false,
                });
            }
        } else if l == "STATE active" {
            // the source is back: to the state the session had reached (a source that returns during the preparation does not make it "recording")
            if !stopping {
                let next = if self.startup_done {
                    RecState::Recording
                } else if self.first_picture_seen {
                    RecState::EncoderInit
                } else {
                    RecState::Starting
                };
                self.set_state(next);
            }
        } else if l == "STATE rejected-return" {
            if !stopping {
                self.set_state(RecState::SourceLost {
                    rejected_return: true,
                });
            }
        } else if let Some(rest) = l.strip_prefix("REFUSED ") {
            let (stage, why) = rest.split_once(':').unwrap_or((rest, ""));
            let stage = match stage.trim() {
                "select" => Msg::new("rec.stage.select"),
                "authorize" => Msg::new("rec.stage.authorize"),
                "start" => Msg::new("rec.stage.start"),
                other => Msg::new("common.verbatim").text("text", other),
            };
            self.set_state(RecState::Refused {
                why: Msg::new("rec.refused.worker").sub("stage", stage),
                detail: why.trim().to_string(),
            });
        } else if let Some(json) = l.strip_prefix("ENDED ") {
            // the end report is the second proof of the time axis (the `RECORDING` line may have been dropped by the bounded reader, or an older worker does
            // not print it)
            if json.contains("\"reached_recording\":true") {
                self.startup_done = true;
            }
        } else if let Some(json) = l.strip_prefix("SOURCE ") {
            let reason = ["UserRequest", "SourceGone", "DiskExhausted", "Fault"]
                .into_iter()
                .find(|r| json.contains(&format!("Ended({r})")))
                .map(str::to_string);
            if let Some(s) = self.session.as_mut() {
                s.end_reason = reason;
            }
        }
    }

    fn on_exit(&mut self, code: Option<i32>) {
        let Some(mut s) = self.session.take() else {
            return;
        };
        s.exited = true;
        self.ended_at = Some(Instant::now());
        self.event(
            "worker-exited",
            &format!(
                "\"code\":{},\"dropped_lines\":{}",
                code.map_or("null".to_string(), |c| c.to_string()),
                s.dropped.load(Ordering::Relaxed)
            ),
        );
        if matches!(self.state, RecState::Refused { .. }) {
            return;
        }
        let file = s.out_dir.join("seg-000000.mp4");
        let secs = s
            .recording_at
            .map_or(0.0, |t| t.elapsed().as_secs_f64())
            .min(s.started.elapsed().as_secs_f64());
        let file = file.display().to_string();
        let grace = i64::try_from(GRACE_MS / 1000).unwrap_or(i64::MAX);
        let (summary, ok) = end_summary(
            s.end_reason.as_deref(),
            code,
            self.startup_done,
            matches!(s.target, RecTarget::Window(_)),
            grace,
            file,
        );
        self.event(
            "ended",
            &format!(
                "\"reason\":{},\"ok\":{ok},\"captured_s\":{secs:.1}",
                json_str(s.end_reason.as_deref().unwrap_or("none"))
            ),
        );
        self.set_state(RecState::Ended { summary, ok });
    }

    /// Draws the window (and keeps the worker's state current even when the window is closed).
    pub fn show(&mut self, ctx: &egui::Context) {
        self.pump();
        if self.session.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if !self.open {
            self.release_preview();
            return;
        }
        self.take_list(ctx);
        self.take_monitors();
        if self.refresh_pending {
            self.refresh(ctx);
        }
        let mut open = true;
        let mut action: Option<Action> = None;
        let width = (ctx.content_rect().width() - 48.0).clamp(320.0, 640.0);
        // the id does not come from the (translated) title: a language switch keeps the window, its position and size
        egui::Window::new(t("rec.title"))
            .id(egui::Id::unique("mf.rec.window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .constrain_to(crate::start_ui::below_nav(ctx))
            .default_width(width)
            .show(ctx, |ui| action = self.body(ui));
        self.apply_action(action, ctx);
        if !open {
            self.toggle();
        }
    }

    /// Task 055: the same window content on the Recording screen (no floating window): the caller sets open with the screen.
    pub fn show_inline(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.pump();
        if self.session.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if !self.open {
            return;
        }
        self.take_list(&ctx);
        self.take_monitors();
        if self.refresh_pending {
            self.refresh(&ctx);
        }
        let action = self.body(ui);
        self.apply_action(action, &ctx);
    }

    /// Task 056: a recording that is starting, running, waiting for a lost source or ending: the bar shows it on EVERY screen (the way to stop it
    /// must not depend on the screen shown). `None` when nothing is recorded.
    pub fn activity(&self) -> Option<RecActivity> {
        self.session.as_ref()?;
        Some(RecActivity {
            state_key: self.state.key(),
            can_stop: !matches!(self.state, RecState::Stopping),
        })
    }

    /// Task 055: the screen opens and closes the picker with the Recording screen (a refresh of the window list happens when it opens).
    pub fn set_open(&mut self, on: bool) {
        if self.open != on {
            self.toggle();
        }
    }

    fn apply_action(&mut self, action: Option<Action>, ctx: &egui::Context) {
        match action {
            Some(Action::Refresh) => {
                self.event("refresh", "");
                self.refresh(ctx);
            }
            Some(Action::Select(i)) => {
                if let Some(e) = self.entries.get(i) {
                    let b = e.identity.binding;
                    self.selected = Some(e.identity.clone());
                    self.notice = None;
                    self.event("select", &format!("\"pid\":{},\"hwnd\":{}", b.pid, b.hwnd));
                }
            }
            Some(Action::Mode(m)) => self.set_mode(m, ctx),
            Some(Action::SelectMonitor(i)) => {
                if let Some(e) = self.monitors.get(i) {
                    let h = e.identity.hmonitor;
                    self.monitor_selected = Some(e.identity.clone());
                    self.notice = None;
                    self.event("select", &format!("\"mode\":\"monitor\",\"hmonitor\":{h}"));
                }
            }
            Some(Action::Start) => {
                self.command(RecCommand::Start, CommandOrigin::Button, ctx);
            }
            Some(Action::Stop) => {
                self.command(RecCommand::Stop, CommandOrigin::Button, ctx);
            }
            None => {}
        }
    }

    fn status_text(&self) -> Msg {
        let target = || match self.session.as_ref() {
            Some(s) => s.target.label(),
            None => Msg::new("common.verbatim").text("text", "?"),
        };
        let grace = i64::try_from(GRACE_MS / 1000).unwrap_or(i64::MAX);
        match &self.state {
            RecState::Idle => Msg::new("rec.status.idle"),
            RecState::Starting => Msg::new("rec.status.starting").sub("target", target()),
            RecState::EncoderInit => Msg::new("rec.status.encoder-init").sub("target", target()),
            RecState::Recording => Msg::new("rec.status.recording").sub("target", target()),
            RecState::SourceLost { rejected_return } => {
                if *rejected_return {
                    Msg::new("rec.status.lost-rejected").num("secs", grace)
                } else {
                    Msg::new("rec.status.lost").num("secs", grace)
                }
            }
            RecState::Stopping => Msg::new("rec.status.stopping"),
            RecState::Refused { why, .. } => Msg::new("rec.status.refused").sub("why", why.clone()),
            RecState::Ended { summary, .. } => {
                Msg::new("rec.status.ended").sub("summary", summary.clone())
            }
        }
    }

    fn body(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        // 056C (L-358): the screen in the style of Start — a title with the state, the choice of the source and its preview as one card, the main
        // action as another, the extra information last. Every control, shortcut and safeguard is the same as before; only the order and grouping changed.
        if let Err(e) = &self.cfg.scope {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                Msg::new("rec.scope-error")
                    .text("error", e.clone())
                    .render(),
            );
        }
        // what is being recorded: unmistakable while a session runs
        let status = self.status_text().render();
        let color = match self.state {
            RecState::Recording => egui::Color32::from_rgb(230, 70, 70),
            RecState::SourceLost { .. } | RecState::Refused { .. } => {
                egui::Color32::from_rgb(240, 170, 60)
            }
            _ => crate::theme::TEXT_DIM,
        };
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(t("rec.heading"))
                    .size(30.0)
                    .strong()
                    .color(crate::theme::TEXT),
            );
            ui.add_space(12.0);
            // what the recording contains, stated plainly: the picture of the chosen window, no audio
            ui.colored_label(crate::theme::TEXT_DIM, t("rec.video-only"));
        });
        let r = ui.label(egui::RichText::new(status).color(color).strong());
        a11y_id(ui, &r, "mf.rec.status");
        if let Some(s) = &self.session {
            ui.small(s.target.distinguisher().render());
        }
        if let RecState::Refused { detail, .. } = &self.state
            && !detail.is_empty()
        {
            ui.small(
                Msg::new("rec.detail")
                    .text("detail", detail.clone())
                    .render(),
            );
        }
        if let Some(n) = &self.notice {
            ui.colored_label(egui::Color32::from_rgb(240, 170, 60), n.render());
        }
        ui.add_space(8.0);
        let avail_w = ui.available_width();
        let small = avail_w < 700.0;
        if self.mode == SourceMode::Monitor {
            // --- card 1: the source (its kind, the refresh and the list of monitors)
            rec_card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.source_header(ui, &mut action);
                ui.add_space(8.0);
                self.release_preview();
                self.monitor_rows(ui, &mut action);
            });
            ui.add_space(10.0);
            self.action_block(ui, &mut action);
        } else {
            // 057: the list of windows on the left (about 390 points; 270 in a small window), the preview and the main action in the rest of the width.
            // In a narrow area the list keeps its place and the preview shrinks.
            let list_w = if small { 270.0 } else { 390.0 };
            let gap = 16.0;
            let right_w = (avail_w - list_w - gap).max(120.0);
            // the page scrolls, so the height left on the screen is measured from the window, not from the (unbounded) scroll content
            let area_h = (ui.ctx().content_rect().bottom() - ui.cursor().min.y - 12.0).max(200.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(list_w, area_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_width(list_w);
                        ui.set_max_width(list_w);
                        rec_card().show(ui, |ui| {
                            ui.set_width(list_w - 34.0);
                            self.source_header(ui, &mut action);
                            ui.add_space(6.0);
                            self.window_rows(ui, &mut action, (area_h - 112.0).max(110.0));
                        });
                    },
                );
                ui.add_space(gap);
                ui.allocate_ui_with_layout(
                    egui::vec2(right_w, area_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_width(right_w);
                        ui.set_max_width(right_w);
                        self.preview_panel(ui, right_w, (area_h - 150.0).max(70.0));
                        ui.add_space(8.0);
                        self.action_block(ui, &mut action);
                    },
                );
            });
        }
        // --- the extra information, last
        if matches!(self.cfg.scope, Ok(ListScope::OwnProcesses(_))) {
            ui.add_space(6.0);
            ui.small(t("rec.test-mode"));
        }
        if !self.worker_lines.is_empty() {
            // an explicit id: the open/closed state does not depend on the (translated) heading
            egui::CollapsingHeader::new(t("rec.worker-lines"))
                .id_salt("mf.rec.worker-lines")
                .show(ui, |ui| {
                    for l in &self.worker_lines {
                        ui.small(l);
                    }
                });
        }
        action
    }

    /// The source mode switch (Window / Monitor) and the refresh of the list.
    fn source_header(&mut self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        // the source mode (Task 036): switching starts nothing and is not possible while a recording runs
        ui.horizontal_wrapped(|ui| {
            ui.label(t("rec.source"));
            let idle = self.session.is_none();
            for (m, key, id) in [
                (SourceMode::Window, "rec.mode.window", "mf.rec.mode.window"),
                (
                    SourceMode::Monitor,
                    "rec.mode.monitor",
                    "mf.rec.mode.monitor",
                ),
            ] {
                let r = ui.add_enabled(idle, egui::Button::selectable(self.mode == m, t(key)));
                a11y_id(ui, &r, id);
                if r.clicked() {
                    *action = Some(Action::Mode(m));
                }
            }
            let (refresh_text, refresh_hint) = match self.mode {
                SourceMode::Window => ("rec.refresh.windows", "rec.refresh.windows-hint"),
                SourceMode::Monitor => ("rec.refresh.monitors", "rec.refresh.monitors-hint"),
            };
            let r = ui.button(t(refresh_text)).on_hover_text(t(refresh_hint));
            a11y_id(ui, &r, "mf.rec.refresh");
            if r.clicked() {
                *action = Some(Action::Refresh);
            }
        });
    }

    /// What will be recorded and the main action (Start, Stop). The first state is "choose a window": nothing is selected for the user.
    fn action_block(&mut self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        rec_card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let sel_text = if self.mode == SourceMode::Monitor {
                match self.selected_monitor() {
                    Some(e) => Msg::new("rec.selected.monitor")
                        .sub("name", ui_text::monitor_name(e))
                        .sub("mode", ui_text::monitor_mode(e))
                        .sub("detail", ui_text::monitor_distinguisher(e)),
                    None => Msg::new("rec.selected.monitor-none"),
                }
            } else {
                match self.selected_entry() {
                    Some(e) => Msg::new("rec.selected.window")
                        .text("title", e.title.clone())
                        .text("app", e.app.clone())
                        .sub("detail", ui_text::window_distinguisher(e)),
                    None => Msg::new("rec.selected.window-none"),
                }
            };
            let r = ui.label(sel_text.render());
            a11y_id(ui, &r, "mf.rec.selected");
            ui.horizontal_wrapped(|ui| {
                let blocker = self.start_blocker();
                let start = ui.add_enabled(
                    blocker.is_none(),
                    crate::theme::primary_button(t("rec.start")),
                );
                let start = match &blocker {
                    Some(b) => start.on_disabled_hover_text(b.render()),
                    None => start.on_hover_text(t(match self.mode {
                        SourceMode::Window => "rec.start.hint-window",
                        SourceMode::Monitor => "rec.start.hint-monitor",
                    })),
                };
                a11y_id(ui, &start, "mf.rec.start");
                if start.clicked() {
                    *action = Some(Action::Start);
                }
                let can_stop = self.session.as_ref().is_some_and(|s| s.stdin.is_some());
                let stop = ui.add_enabled(can_stop, egui::Button::new(t("rec.stop")));
                a11y_id(ui, &stop, "mf.rec.stop");
                if stop.clicked() {
                    *action = Some(Action::Stop);
                }
            });
            if let Some(b) = self.start_blocker()
                && self.session.is_none()
            {
                ui.small(b.render());
            }
            ui.small(t(if self.mode == SourceMode::Monitor {
                "rec.audio.monitor"
            } else {
                "rec.audio.window"
            }));
        });
    }

    fn window_rows(&self, ui: &mut egui::Ui, action: &mut Option<Action>, max_h: f32) {
        if self.listing.is_some() {
            ui.label(t("rec.windows.searching"));
        } else {
            let n = i64::try_from(self.entries.len()).unwrap_or(i64::MAX);
            ui.label(Msg::new("rec.windows.count").num("n", n).render());
        }
        if self.selected.is_none() {
            // the first state: nothing is chosen for the user
            ui.label(
                egui::RichText::new(t("rec.choose"))
                    .strong()
                    .color(crate::theme::ACCENT),
            );
        }
        egui::ScrollArea::vertical()
            .max_height(max_h)
            .min_scrolled_height(max_h.min(110.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (i, e) in self.entries.iter().enumerate() {
                    let selected = self.selected.as_ref() == Some(&e.identity);
                    let avail = match &e.availability {
                        Availability::Available => Msg::new("rec.window.available"),
                        Availability::Hidden(w) => {
                            Msg::new("rec.window.hidden").sub("why", ui_text::reason(w))
                        }
                        Availability::Unsupported(w) => {
                            Msg::new("rec.window.unsupported").sub("why", ui_text::reason(w))
                        }
                        Availability::Gone(w) => {
                            Msg::new("rec.window.gone").sub("why", ui_text::reason(w))
                        }
                    };
                    let ok = matches!(e.availability, Availability::Available);
                    // two lines, cut to the width of the column (the full text is in the tooltip): the title; below it the application, what tells this
                    // window apart from other windows of the same application, and the state. Technical ids stay out of the row.
                    // a window that cannot be recorded says why first: the end of a long row is cut
                    let sub = Msg::new(if ok {
                        "rec.window.sub"
                    } else {
                        "rec.window.sub-refused"
                    })
                    .text("app", e.app.clone())
                    .sub("detail", ui_text::window_distinguisher(e))
                    .sub("avail", avail)
                    .render();
                    let row_w = ui.available_width();
                    let (rect, r) =
                        ui.allocate_exact_size(egui::vec2(row_w, 44.0), egui::Sense::click());
                    let hovered = r.hovered();
                    if selected || hovered {
                        ui.painter().rect_filled(
                            rect,
                            6.0,
                            if selected {
                                crate::theme::BG_WIDGET
                            } else {
                                crate::theme::BG_APP
                            },
                        );
                    }
                    if selected {
                        ui.painter().rect_stroke(
                            rect,
                            6.0,
                            egui::Stroke::new(1.0, crate::theme::ACCENT),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let text_x = rect.min.x + 30.0;
                    let text_w = (rect.max.x - text_x - 8.0).max(40.0);
                    if let Some(tex) = self.textures.get(i).and_then(Option::as_ref) {
                        let icon = egui::Rect::from_min_size(
                            egui::pos2(rect.min.x + 8.0, rect.center().y - 8.0),
                            egui::vec2(16.0, 16.0),
                        );
                        egui::Image::new(tex).paint_at(ui, icon);
                    }
                    let title_g = ui.painter().layout_job(egui::text::LayoutJob {
                        wrap: egui::text::TextWrapping::truncate_at_width(text_w),
                        ..egui::text::LayoutJob::simple_singleline(
                            e.title.clone(),
                            egui::FontId::proportional(14.0),
                            if selected {
                                crate::theme::ACCENT
                            } else {
                                crate::theme::TEXT
                            },
                        )
                    });
                    let sub_g = ui.painter().layout_job(egui::text::LayoutJob {
                        wrap: egui::text::TextWrapping::truncate_at_width(text_w),
                        ..egui::text::LayoutJob::simple_singleline(
                            sub.clone(),
                            egui::FontId::proportional(12.0),
                            if ok {
                                crate::theme::TEXT_DIM
                            } else {
                                crate::theme::WARNING
                            },
                        )
                    });
                    ui.painter().galley(
                        egui::pos2(text_x, rect.min.y + 4.0),
                        title_g,
                        crate::theme::TEXT,
                    );
                    ui.painter().galley(
                        egui::pos2(text_x, rect.min.y + 23.0),
                        sub_g,
                        crate::theme::TEXT_DIM,
                    );
                    let full = format!("{}\n{sub}", e.title);
                    let r = r.on_hover_text(full.clone());
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, selected, &full)
                    });
                    a11y_id(ui, &r, &format!("mf.rec.window-item.{i}"));
                    if r.clicked() {
                        *action = Some(Action::Select(i));
                    }
                }
                if self.entries.is_empty() {
                    ui.small(t("rec.windows.empty"));
                }
            });
    }

    fn monitor_rows(&self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        if self.monitor_listing.is_some() {
            ui.label(t("mon.reading"));
        } else {
            let n = i64::try_from(self.monitors.len()).unwrap_or(i64::MAX);
            ui.label(Msg::new("mon.count").num("n", n).render());
        }
        if let Some(p) = &self.monitor_problem {
            ui.colored_label(
                egui::Color32::from_rgb(240, 170, 60),
                Msg::new("mon.problem")
                    .sub("problem", ui_text::reason(p))
                    .render(),
            );
        }
        egui::ScrollArea::vertical()
            .id_salt("mf.rec.monitors")
            .max_height(320.0)
            .min_scrolled_height(320.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (i, e) in self.monitors.iter().enumerate() {
                    let selected = self.monitor_selected.as_ref() == Some(&e.identity);
                    let text = monitor_row(e);
                    let r = ui.selectable_label(selected, text.render());
                    a11y_id(ui, &r, &format!("mf.rec.monitor-item.{i}"));
                    if r.clicked() {
                        *action = Some(Action::SelectMonitor(i));
                    }
                }
                if self.monitors.is_empty() && self.monitor_listing.is_none() {
                    ui.small(t("mon.empty"));
                }
            });
        if !self.worker_lines.is_empty() {
            // an explicit id: the open/closed state does not depend on the (translated) heading
            egui::CollapsingHeader::new(t("rec.worker-lines"))
                .id_salt("mf.rec.worker-lines")
                .show(ui, |ui| {
                    for l in &self.worker_lines {
                        ui.small(l);
                    }
                });
        }
    }
}

impl Drop for Recorder {
    /// Closing the program stops a running recording in order (the file is finished), waiting a bounded time; the Job object ends the worker anyway.
    fn drop(&mut self) {
        self.stop();
        if let Some(s) = self.session.as_ref() {
            let deadline = Instant::now() + Duration::from_secs(8);
            while Instant::now() < deadline {
                match s.rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(WorkerMsg::Exited(_))
                    | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    _ => {}
                }
            }
        }
    }
}

/// One line of the monitor list: name, primary flag, mode, what tells it apart, availability.
fn monitor_row(e: &MonitorEntry) -> Msg {
    let avail = match &e.availability {
        Availability::Available => Msg::new("mon.available"),
        Availability::Hidden(w) => Msg::new("mon.hidden").sub("why", ui_text::reason(w)),
        Availability::Unsupported(w) => Msg::new("mon.unsupported").sub("why", ui_text::reason(w)),
        Availability::Gone(w) => Msg::new("mon.gone").sub("why", ui_text::reason(w)),
    };
    Msg::new(if e.primary {
        "mon.row-primary"
    } else {
        "mon.row"
    })
    .sub("name", ui_text::monitor_name(e))
    .sub("mode", ui_text::monitor_mode(e))
    .sub("detail", ui_text::monitor_distinguisher(e))
    .sub("avail", avail)
}

enum Action {
    Refresh,
    Select(usize),
    Mode(SourceMode),
    SelectMonitor(usize),
    Start,
    Stop,
}

/// The card frame of the Recording screen.
fn rec_card() -> egui::Frame {
    egui::Frame::new()
        .fill(crate::theme::BG_CARD)
        .stroke(egui::Stroke::new(1.0, crate::theme::BORDER))
        .corner_radius(14)
        .inner_margin(egui::Margin::same(16))
}

fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// The configuration from the command line of `mf-library`.
pub fn config_from(
    get: &dyn Fn(&str) -> Option<String>,
    data_root: &Path,
    ffmpeg_dir: Option<&Path>,
) -> RecorderConfig {
    let scope = ListScope::parse(&get("--rec-scope").unwrap_or_else(|| "session".into()));
    RecorderConfig {
        worker: get("--rec-worker").map(PathBuf::from),
        ffmpeg: get("--rec-ffmpeg").map(PathBuf::from).or_else(|| {
            ffmpeg_dir
                .map(|d| d.join("ffmpeg.exe"))
                .filter(|p| p.is_file())
        }),
        out_root: get("--rec-out").map_or_else(|| data_root.join("recordings"), PathBuf::from),
        scope,
        event_log: get("--rec-event-log").map(PathBuf::from),
        seconds: get("--rec-seconds")
            .and_then(|v| v.parse().ok())
            .unwrap_or(MAX_SECONDS)
            .clamp(1, MAX_SECONDS),
        encoder: get("--rec-encoder"),
        fps: get("--rec-fps")
            .and_then(|v| v.parse().ok())
            .unwrap_or(30)
            .clamp(1, 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> RecorderConfig {
        RecorderConfig {
            worker: Some(PathBuf::from("Z:/none/mf-rec-worker.exe")),
            ffmpeg: Some(PathBuf::from("Z:/none/ffmpeg.exe")),
            out_root: PathBuf::from("Z:/none/out"),
            scope: Ok(ListScope::OwnProcesses(vec![(1, 2)])),
            event_log: None,
            seconds: 10,
            encoder: None,
            fps: 30,
        }
    }

    #[test]
    fn recording_is_shown_only_when_the_time_axis_is_published() {
        let mut r = Recorder::new(cfg());
        r.state = RecState::Starting;
        r.on_line("STARTED pid=1 size=640x360");
        assert_eq!(r.state, RecState::Starting, "STARTED is not a picture");
        r.on_line("AUTHORIZED policy=user-selected-window scope=\"x\"");
        assert_eq!(r.state, RecState::Starting);
        // Task 041 (ADR 0071, L-261): the first picture of the source - and even the priming picture in the encoder's pipe - is NOT recording
        r.on_line("CAPTURING first-picture");
        assert_eq!(
            r.state,
            RecState::EncoderInit,
            "M1: the first picture is not recording"
        );
        r.on_line("ENCODER-INIT ms=210.4");
        assert_eq!(r.state, RecState::EncoderInit);
        // "ready" is internal: it neither shows "recording" nor leaves the preparation by itself
        r.on_line("ENCODER-READY ms=1630.2");
        assert_eq!(
            r.state,
            RecState::EncoderInit,
            "a ready encoder is not yet a published time axis"
        );
        r.on_line("RECORDING ms=1760.9");
        assert_eq!(r.state, RecState::Recording);
        r.on_line("STATE lost");
        assert!(matches!(
            r.state,
            RecState::SourceLost {
                rejected_return: false
            }
        ));
        r.on_line("STATE rejected-return");
        assert!(matches!(
            r.state,
            RecState::SourceLost {
                rejected_return: true
            }
        ));
        r.on_line("STATE active");
        assert_eq!(r.state, RecState::Recording);
    }

    #[test]
    fn a_source_that_returns_during_the_preparation_does_not_make_the_session_recording() {
        let mut r = Recorder::new(cfg());
        r.state = RecState::Starting;
        r.on_line("CAPTURING first-picture");
        r.on_line("STATE lost");
        assert!(matches!(r.state, RecState::SourceLost { .. }));
        r.on_line("STATE active");
        assert_eq!(
            r.state,
            RecState::EncoderInit,
            "a source that is back is not a published time axis"
        );
        r.on_line("RECORDING ms=900.0");
        assert_eq!(r.state, RecState::Recording);
        // after the start a loss and a return go back to recording, as before
        r.on_line("STATE lost");
        r.on_line("STATE active");
        assert_eq!(r.state, RecState::Recording);
    }

    #[test]
    fn the_end_report_and_late_lines_decide_the_start_up_summary_not_the_loss_of_a_line() {
        // the `RECORDING` line was dropped by the bounded reader: the end report still proves the time axis existed
        let mut r = Recorder::new(cfg());
        r.state = RecState::EncoderInit;
        assert!(!r.startup_done);
        r.on_line("ENDED {\"startup\":{\"reached_recording\":false}}");
        assert!(
            !r.startup_done,
            "a report without a time axis proves nothing"
        );
        r.on_line("ENDED {\"startup\":{\"reached_recording\":true,\"prime_slots\":1}}");
        assert!(r.startup_done);
        // `RECORDING` arriving while the user's stop is already under way (the axis was published just before it) still counts: the stop is then a stop
        // of a real recording
        let mut s = Recorder::new(cfg());
        s.state = RecState::Stopping;
        s.on_line("RECORDING ms=9.0");
        assert!(s.startup_done);
        assert_eq!(s.state, RecState::Stopping);
        // the exact words: a longer word that merely starts with one of them is not that line
        assert!(line_is("RECORDING", "RECORDING") && line_is("RECORDING ms=1.0", "RECORDING"));
        assert!(
            !line_is("RECORDING-LATER", "RECORDING") && !line_is("ENCODER-READYX", "ENCODER-READY")
        );
        let mut t = Recorder::new(cfg());
        t.state = RecState::Starting;
        t.on_line("RECORDING-LATER ms=1.0");
        assert_eq!(t.state, RecState::Starting);
        assert!(!t.startup_done);
    }

    /// Task 041 (session 6, A4; replaces the session-5 rule "ignored in the whole preparation"): a deliberate press cancels the preparation in every
    /// state that has a session (a lost source included), is ignored while stopping, never starts another source, and a late press right after a session
    /// ended starts nothing. A deterministic table over the pure decision.
    #[test]
    fn a_deliberate_hotkey_press_cancels_the_preparation_and_a_late_one_starts_nothing() {
        use RecState::*;
        let lost = SourceLost {
            rejected_return: false,
        };
        // preparing (the time axis does not exist yet): a press is a Stop, a lost source included - never a start
        for st in [Starting, EncoderInit, lost.clone()] {
            assert_eq!(
                toggle_action(&st, true, false),
                ToggleAction::Stop,
                "{st:?}"
            );
        }
        // already stopping: nothing changes (no second stop, no start)
        assert_eq!(toggle_action(&Stopping, true, false), ToggleAction::Ignore);
        // a recording (also with a lost source) is stopped
        assert_eq!(toggle_action(&lost, true, false), ToggleAction::Stop);
        assert_eq!(toggle_action(&Recording, true, false), ToggleAction::Stop);
        // no session: a toggle starts the recording of the source the user chose, nothing else (the start refuses a missing or stale choice)
        assert_eq!(toggle_action(&Idle, false, false), ToggleAction::Start);
        assert_eq!(toggle_action(&lost, false, false), ToggleAction::Start);
        // ... except right after a session ended: a late event (the second press of a cancel, an event after the loss of the source) starts nothing
        for st in [Idle, lost.clone(), Recording] {
            assert_eq!(
                toggle_action(&st, false, true),
                ToggleAction::Ignore,
                "{st:?}"
            );
        }
        // and never a stop without a session
        for st in [Idle, lost.clone(), Recording] {
            assert_ne!(toggle_action(&st, false, false), ToggleAction::Stop);
        }
    }

    #[test]
    fn a_source_that_returns_before_any_picture_goes_back_to_starting_not_to_the_encoder() {
        let mut r = Recorder::new(cfg());
        r.state = RecState::Starting;
        r.on_line("STATE lost");
        assert!(matches!(r.state, RecState::SourceLost { .. }));
        r.on_line("STATE active");
        assert_eq!(
            r.state,
            RecState::Starting,
            "no picture has arrived, no encoder is opening"
        );
        r.on_line("CAPTURING first-picture");
        assert_eq!(r.state, RecState::EncoderInit);
        r.on_line("STATE lost");
        r.on_line("STATE active");
        assert_eq!(r.state, RecState::EncoderInit);
        r.on_line("RECORDING ms=5.0");
        r.on_line("STATE lost");
        r.on_line("STATE active");
        assert_eq!(r.state, RecState::Recording);
    }

    #[test]
    fn startup_lines_never_revive_a_session_that_is_stopping() {
        let mut r = Recorder::new(cfg());
        r.state = RecState::Stopping;
        for l in [
            "CAPTURING first-picture",
            "ENCODER-INIT ms=1.0",
            "ENCODER-READY ms=2.0",
            "RECORDING ms=3.0",
        ] {
            r.on_line(l);
            assert_eq!(r.state, RecState::Stopping, "{l}");
        }
    }

    #[test]
    fn a_stop_before_the_time_axis_is_a_cancelled_start_not_a_finished_recording() {
        // M4: a start cancelled during the preparation must not be reported as a successful recording
        let (m, ok) = end_summary(Some("UserRequest"), Some(0), false, true, 2, "f.mp4".into());
        assert_eq!(m.key, "rec.ended.cancelled");
        assert!(!ok);
        // a stop before the first picture: the worker exits with 1 (nothing was written) - still a cancelled start, never "finished with an error"
        let (m, ok) = end_summary(Some("UserRequest"), Some(1), false, true, 2, "f.mp4".into());
        assert_eq!((m.key, ok), ("rec.ended.cancelled", false));
        let (m, ok) = end_summary(Some("UserRequest"), Some(0), true, true, 2, "f.mp4".into());
        assert_eq!(m.key, "rec.ended.user");
        assert!(ok);
        // the other outcomes are unchanged by the start-up state, except that an error BEFORE the time axis existed is "not started", never "finished"
        for started in [false, true] {
            let (m, ok) = end_summary(Some("SourceGone"), Some(1), started, true, 2, "f".into());
            assert_eq!((m.key, ok), ("rec.ended.window-gone", false));
            let (m, ok) = end_summary(Some("Fault"), Some(1), started, true, 2, "f".into());
            assert_eq!(
                (m.key, ok),
                (
                    if started {
                        "rec.ended.error"
                    } else {
                        "rec.ended.start-failed"
                    },
                    false
                )
            );
            let (m, ok) = end_summary(None, Some(3), started, true, 2, "f".into());
            assert_eq!((m.key, ok), ("rec.ended.unexpected", false));
        }
    }

    #[test]
    fn the_preparation_state_has_a_stable_name_and_a_text_in_both_languages() {
        let mut r = Recorder::new(cfg());
        r.state = RecState::EncoderInit;
        assert_eq!(r.state.key(), "encoder-init");
        let msg = r.status_text();
        assert_eq!(msg.key, "rec.status.encoder-init");
        let (pl, en) = (
            msg.render_in(localization::Lang::PL),
            msg.render_in(localization::Lang::EN),
        );
        assert!(pl.contains("Przygotowanie"), "{pl}");
        assert!(en.contains("Preparing"), "{en}");
        assert_ne!(pl, en);
        // rendering in another language is a view: the engine state is untouched
        assert_eq!(r.state, RecState::EncoderInit);
    }

    /// Task 041, session 2 (K8): the language is switched while the session goes through the preparation and the recording, with the real protocol lines. The
    /// switch is a view: the session state, the key of the message and the stable state name never change; the text follows the language at once, in
    /// every phase, in both directions.
    #[test]
    fn switching_the_language_during_the_preparation_and_the_recording_changes_only_the_text() {
        use localization::Lang;
        let (pl, en) = (Lang::PL, Lang::EN);
        let mut r = Recorder::new(cfg());
        r.state = RecState::Starting;
        let phases: [(Option<&str>, RecState, &str, &str, &str); 4] = [
            (
                None,
                RecState::Starting,
                "rec.status.starting",
                "Uruchamianie",
                "Starting",
            ),
            (
                Some("CAPTURING first-picture"),
                RecState::EncoderInit,
                "rec.status.encoder-init",
                "Przygotowanie",
                "Preparing",
            ),
            (
                Some("ENCODER-READY ms=900.0"),
                RecState::EncoderInit,
                "rec.status.encoder-init",
                "Przygotowanie",
                "Preparing",
            ),
            (
                Some("RECORDING ms=1100.0"),
                RecState::Recording,
                "rec.status.recording",
                "Nagrywanie",
                "Recording",
            ),
        ];
        r.on_line("STARTED pid=1 size=640x360");
        for (line, expect_state, key, word_pl, word_en) in phases {
            if let Some(l) = line {
                r.on_line(l);
            }
            // the language is switched in the middle of the phase, both ways, several times (the setting is per thread: restore at the end)
            let before = (r.state.clone(), r.state.key());
            let mut texts = Vec::new();
            for lang in [pl, en, pl, en] {
                localization::set_current(lang);
                let m = r.status_text();
                assert_eq!(
                    m.key, key,
                    "the message key must not depend on the language"
                );
                texts.push(m.render());
                assert_eq!(
                    (r.state.clone(), r.state.key()),
                    before,
                    "switching the language changed the session state"
                );
            }
            localization::set_current(Lang::EN);
            assert_eq!(r.state, expect_state);
            assert!(
                texts[0].contains(word_pl) && texts[2].contains(word_pl),
                "{texts:?}"
            );
            assert!(
                texts[1].contains(word_en) && texts[3].contains(word_en),
                "{texts:?}"
            );
            assert_ne!(texts[0], texts[1], "the language did not change the text");
        }
        // the session goes on after the switches exactly as it would have without them: a stop is still a stop
        r.on_line("STATE lost");
        assert!(matches!(r.state, RecState::SourceLost { .. }));
        localization::set_current(Lang::EN);
    }

    #[test]
    fn a_refusal_is_shown_as_a_refusal_not_as_a_recording() {
        let mut r = Recorder::new(cfg());
        r.state = RecState::Starting;
        r.on_line("REFUSED authorize: this is not the window the user chose");
        assert!(
            matches!(r.state, RecState::Refused { ref why, ref detail } if why.key == "rec.refused.worker"
                && why.args.iter().any(|(n, a)| *n == "stage" && matches!(a, localization::Arg::Msg(m) if m.key == "rec.stage.authorize"))
                && detail.contains("not the window"))
        );
        assert_eq!(r.status_text().key, "rec.status.refused");
        // the same state in both languages: the stage is translated, the worker's detail is not
        let RecState::Refused { why, .. } = &r.state else {
            unreachable!()
        };
        let (pl, en) = (
            why.render_in(localization::Lang::PL),
            why.render_in(localization::Lang::EN),
        );
        assert!(
            pl.contains("autoryzacja") && en.contains("authori"),
            "{pl} / {en}"
        );
    }

    #[test]
    fn start_needs_a_selection_of_an_available_window() {
        let r = Recorder::new(cfg());
        assert_eq!(r.start_blocker().unwrap().key, "rec.blocker.choose-window");
    }

    #[test]
    fn the_hotkey_uses_the_button_contract_refuses_without_a_choice_and_ignores_bursts() {
        let ctx = egui::Context::default();
        let mut r = Recorder::new(cfg());
        // no window chosen: refused with the reason, the window opens, nothing is chosen or started
        let o = r.command(RecCommand::Toggle, CommandOrigin::Hotkey, &ctx);
        assert!(
            matches!(o, CommandOutcome::Refused(ref w) if w.key == "rec.blocker.choose-window"),
            "{o:?}"
        );
        assert!(
            matches!(r.state, RecState::Refused { ref why, .. } if why.key == "rec.refused.hotkey")
        );
        assert!(r.open && r.selected.is_none() && r.session.is_none());
        // a second press right after it is one burst
        assert_eq!(
            r.command(RecCommand::Toggle, CommandOrigin::Hotkey, &ctx),
            CommandOutcome::Ignored("ignored-burst")
        );
        // the button: the same check, but no window is opened for it and no burst rule
        let mut b = Recorder::new(cfg());
        assert!(matches!(
            b.command(RecCommand::Start, CommandOrigin::Button, &ctx),
            CommandOutcome::Refused(_)
        ));
        assert!(matches!(
            b.command(RecCommand::Start, CommandOrigin::Button, &ctx),
            CommandOutcome::Refused(_)
        ));
        assert!(!b.open);
        assert_eq!(
            b.command(RecCommand::Stop, CommandOrigin::Button, &ctx),
            CommandOutcome::Ignored("ignored-no-recording")
        );
        // a transition state without a session (inconsistent) or while stopping: the hotkey toggles nothing
        let mut s = Recorder::new(cfg());
        for st in [
            RecState::Starting,
            RecState::EncoderInit,
            RecState::Stopping,
        ] {
            s.state = st;
            s.last_hotkey = None;
            assert_eq!(
                s.command(RecCommand::Toggle, CommandOrigin::Hotkey, &ctx),
                CommandOutcome::Ignored("ignored-transition")
            );
        }
        // after the interval the hotkey is taken again
        r.last_hotkey = Some(Instant::now() - HOTKEY_MIN_INTERVAL - Duration::from_millis(1));
        assert!(matches!(
            r.command(RecCommand::Toggle, CommandOrigin::Hotkey, &ctx),
            CommandOutcome::Refused(_)
        ));
    }

    /// A fixed topology for the UI tests (never the real one): two monitors with the same name.
    struct FixedTopology(std::sync::Mutex<monitor_list::RawTopology>);
    impl MonitorSys for FixedTopology {
        fn read(&self) -> monitor_list::RawTopology {
            self.0.lock().map(|t| t.clone()).unwrap_or_default()
        }
    }
    fn two_monitors() -> monitor_list::RawTopology {
        let t = |id: u32, path: &str, c: u32| monitor_list::RawTarget {
            adapter_luid: 9,
            id,
            available: true,
            technology: 10,
            rotation: 1,
            refresh: (144_000, 1000),
            friendly: "Same Name".into(),
            device_path: path.into(),
            edid: Some((1, 2)),
            connector: c,
        };
        let s = |id: u32, n: u32, x: i32, tg| monitor_list::RawSource {
            adapter_luid: 9,
            id,
            gdi_name: format!(r"\\.\DISPLAY{n}"),
            width: 2560,
            height: 1440,
            x,
            y: 0,
            targets: vec![tg],
        };
        monitor_list::RawTopology {
            sources: vec![s(0, 1, 0, t(1, "a", 1)), s(1, 2, 2560, t(2, "b", 2))],
            monitors: vec![
                monitor_list::RawGdiMonitor {
                    hmonitor: 0x11,
                    gdi_name: r"\\.\DISPLAY1".into(),
                    primary: true,
                    dpi: None,
                },
                monitor_list::RawGdiMonitor {
                    hmonitor: 0x22,
                    gdi_name: r"\\.\DISPLAY2".into(),
                    primary: false,
                    dpi: None,
                },
            ],
            problem: None,
        }
    }
    fn monitor_recorder() -> (Recorder, Arc<FixedTopology>) {
        let sys = Arc::new(FixedTopology(std::sync::Mutex::new(two_monitors())));
        let mut r = Recorder::new(cfg());
        r.monitor_sys = sys.clone();
        r.mode = SourceMode::Monitor;
        r.monitors = monitor_list::list_monitors(sys.as_ref(), r.salt).entries;
        (r, sys)
    }

    #[test]
    fn a_monitor_choice_starts_nothing_and_the_blocked_backend_refuses_button_and_hotkey_alike() {
        let ctx = egui::Context::default();
        let (mut r, _sys) = monitor_recorder();
        assert_eq!(r.start_blocker().unwrap().key, "rec.blocker.choose-monitor");
        r.monitor_selected = Some(r.monitors[1].identity.clone());
        assert!(
            r.session.is_none() && r.state == RecState::Idle,
            "choosing starts nothing"
        );
        let why = r.start_blocker().unwrap();
        assert_eq!(why.key, "rec.blocker.monitor-blocked", "{why:?}");
        // the hotkey: the same contract, a visible refusal; the mode and the choice stay as they were (no switch to a window or another monitor)
        let o = r.command(RecCommand::Toggle, CommandOrigin::Hotkey, &ctx);
        assert!(
            matches!(o, CommandOutcome::Refused(ref w) if w.key == "rec.blocker.monitor-blocked"),
            "{o:?}"
        );
        assert!(r.open && r.session.is_none());
        assert_eq!(r.mode, SourceMode::Monitor);
        assert_eq!(r.monitor_selected.as_ref(), Some(&r.monitors[1].identity));
        let o = r.command(RecCommand::Start, CommandOrigin::Button, &ctx);
        assert!(matches!(o, CommandOutcome::Refused(_)));
        assert!(r.session.is_none());
        // even if the start path is reached directly, it refuses before a worker exists
        r.start(&ctx);
        assert!(r.session.is_none());
        assert!(
            matches!(r.state, RecState::Refused { ref detail, .. } if detail == source_monitor::BLOCKED_REASON)
        );
    }

    #[test]
    fn an_unavailable_or_stale_monitor_choice_is_refused_and_never_replaced() {
        let (mut r, sys) = monitor_recorder();
        let chosen = r.monitors[0].identity.clone();
        r.monitor_selected = Some(chosen.clone());
        let reread = |r: &mut Recorder, t: monitor_list::RawTopology| {
            *sys.0.lock().unwrap() = t;
            let (tx, rx) = sync_channel(1);
            tx.send(monitor_list::list_monitors(sys.as_ref(), r.salt))
                .unwrap();
            r.monitor_listing = Some(rx);
            r.take_monitors();
        };
        // the chosen monitor reports a disconnected target (same identity, still in the topology): the choice stays, the start is refused
        let mut t = two_monitors();
        t.sources[0].targets[0].available = false;
        reread(&mut r, t);
        assert_eq!(r.monitor_selected.as_ref(), Some(&chosen));
        assert!(r.start_blocker().unwrap().key == "rec.blocker.monitor-unavailable");
        // the topology changed (the other monitor moved, the chosen one got another mode, or it is gone): the choice is dropped, never moved to
        // the other monitor with the identical name
        for change in [
            |t: &mut monitor_list::RawTopology| t.sources[1].x = -2560,
            |t: &mut monitor_list::RawTopology| t.sources[0].width = 1920,
            |t: &mut monitor_list::RawTopology| {
                t.sources.remove(0);
                t.monitors.remove(0);
            },
        ] {
            reread(&mut r, two_monitors());
            r.monitor_selected = Some(chosen.clone());
            let mut t = two_monitors();
            change(&mut t);
            reread(&mut r, t);
            assert!(r.monitor_selected.is_none());
            assert!(
                r.notice
                    .as_ref()
                    .is_some_and(|n| n.key == "rec.notice.monitor-dropped")
            );
            assert_eq!(r.start_blocker().unwrap().key, "rec.blocker.choose-monitor");
        }
        reread(&mut r, two_monitors());
        r.monitor_selected = Some(chosen.clone());
        // switching the mode starts nothing and keeps each mode's choice
        let ctx = egui::Context::default();
        r.set_mode(SourceMode::Window, &ctx);
        assert_eq!(r.mode, SourceMode::Window);
        assert_eq!(r.start_blocker().unwrap().key, "rec.blocker.choose-window");
        assert!(r.monitor_selected.is_some() && r.session.is_none());
    }

    #[test]
    fn the_monitor_texts_show_mode_and_distinguisher_but_the_log_gets_no_names() {
        // a real event log: list, a dropped choice, mode switches and a refused hotkey write to it; none of it may carry a name or a GDI name
        let log = std::env::temp_dir().join(format!(
            "mf-rec-monitor-log-test-{}.jsonl",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&log);
        let sys = Arc::new(FixedTopology(std::sync::Mutex::new(two_monitors())));
        let mut c = cfg();
        c.event_log = Some(log.clone());
        let mut r = Recorder::new(c);
        r.monitor_sys = sys.clone();
        let ctx = egui::Context::default();
        r.set_mode(SourceMode::Monitor, &ctx);
        let (tx, rx) = sync_channel(1);
        tx.send(monitor_list::list_monitors(sys.as_ref(), r.salt))
            .unwrap();
        r.monitor_listing = Some(rx);
        r.take_monitors();
        r.monitor_selected = Some(r.monitors[1].identity.clone());
        let _ = r.command(RecCommand::Toggle, CommandOrigin::Hotkey, &ctx);
        let mut gone = two_monitors();
        gone.sources.remove(1);
        let (tx, rx) = sync_channel(1);
        tx.send(monitor_list::list_monitors(
            &FixedTopology(std::sync::Mutex::new(gone)),
            r.salt,
        ))
        .unwrap();
        r.monitor_listing = Some(rx);
        r.take_monitors();
        r.set_mode(SourceMode::Window, &ctx);
        drop(r);
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        for kind in ["monitor-list", "selection-dropped", "mode", "command"] {
            assert!(
                text.contains(&format!("\"{kind}\"")),
                "{kind} logged: {text}"
            );
        }
        for no in ["Same Name", "DISPLAY", "\\\\", "\"name\"", "DisplayPort"] {
            assert!(
                !text.contains(no),
                "the event log must not carry `{no}`: {text}"
            );
        }
        let (r, _sys) = monitor_recorder();
        let e = &r.monitors[1];
        use localization::Lang;
        assert_eq!(
            ui_text::monitor_mode(e).render_in(Lang::EN),
            "2560×1440 · 144.00 Hz · landscape"
        );
        let d = ui_text::monitor_distinguisher(e);
        for l in [Lang::PL, Lang::EN] {
            let d = d.render_in(l);
            assert!(
                d.contains(r"\\.\DISPLAY2") && d.contains("DisplayPort"),
                "{d}"
            );
        }
        // the Polish line keeps the meaning (and the decimal comma); the device name and the connector name are never translated
        localization::set_current(Lang::PL);
        assert_eq!(
            ui_text::monitor_mode(e).render(),
            "2560×1440 · 144,00 Hz · poziomo"
        );
        let row = monitor_row(&r.monitors[0]).render();
        assert!(
            row.contains("Same Name (główny)") && row.contains("dostępny"),
            "{row}"
        );
        localization::set_current(Lang::EN);
        let row = monitor_row(&r.monitors[0]).render();
        assert!(
            row.contains("Same Name (primary)") && row.contains("available"),
            "{row}"
        );
        assert!(!r.monitors[0].primary || r.monitors[0].x == 0);
        // the target label used in the state line names the monitor; event fields carry only the handle
        let t = RecTarget::Monitor(e.clone());
        assert!(
            t.label()
                .render_in(localization::Lang::PL)
                .contains("Same Name")
        );
    }

    #[test]
    fn the_configuration_is_bounded() {
        let get = |k: &str| match k {
            "--rec-seconds" => Some("100000".to_string()),
            "--rec-scope" => Some("own:5:6".to_string()),
            _ => None,
        };
        let c = config_from(&get, Path::new("Z:/d"), None);
        assert_eq!(c.seconds, MAX_SECONDS);
        assert_eq!(c.scope, Ok(ListScope::OwnProcesses(vec![(5, 6)])));
        let bad = |k: &str| (k == "--rec-scope").then(|| "everything".to_string());
        assert!(config_from(&bad, Path::new("Z:/d"), None).scope.is_err());
        assert_eq!(json_str("a\"b\n"), "\"a\\\"b\\u000a\"");
    }
}

#[cfg(test)]
mod preview_geometry_tests {
    use super::*;

    fn r(x0: f32, y0: f32, x1: f32, y1: f32) -> egui::Rect {
        egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1))
    }
    fn own() -> egui::LayerId {
        egui::LayerId::new(egui::Order::Middle, egui::Id::NULL)
    }
    fn other() -> egui::LayerId {
        egui::LayerId::new(egui::Order::Foreground, egui::Id::NULL)
    }
    const PANEL: fn() -> egui::Rect = || r(10.0, 10.0, 330.0, 190.0);

    #[test]
    fn a_fully_visible_uncovered_panel_shows_the_thumbnail() {
        let clip = r(0.0, 0.0, 800.0, 600.0);
        assert!(!preview_hidden(
            clip,
            PANEL(),
            false,
            own(),
            |_| Some(own())
        ));
        assert!(!preview_hidden(clip, PANEL(), false, own(), |_| None));
    }

    #[test]
    fn a_scrolled_or_clipped_panel_hides_it() {
        // the scroll area shows only the top 100 points of the 180-point panel
        let clip = r(0.0, 0.0, 800.0, 100.0);
        assert!(preview_hidden(clip, PANEL(), false, own(), |_| Some(own())));
        // clipped on the left as well
        let clip = r(100.0, 0.0, 800.0, 600.0);
        assert!(preview_hidden(clip, PANEL(), false, own(), |_| Some(own())));
    }

    #[test]
    fn an_open_popup_hides_it() {
        let clip = r(0.0, 0.0, 800.0, 600.0);
        assert!(preview_hidden(clip, PANEL(), true, own(), |_| Some(own())));
    }

    #[test]
    fn another_layer_over_any_checked_point_hides_it() {
        let clip = r(0.0, 0.0, 800.0, 600.0);
        let panel = PANEL();
        // a layer covers only one corner region: each of the five checked points must trigger it
        for pt in [
            panel.center(),
            panel.left_top() + egui::vec2(2.0, 2.0),
            panel.right_top() + egui::vec2(-2.0, 2.0),
            panel.left_bottom() + egui::vec2(2.0, -2.0),
            panel.right_bottom() + egui::vec2(-2.0, -2.0),
        ] {
            let covered = move |p: egui::Pos2| {
                if (p - pt).length() < 1.0 {
                    Some(other())
                } else {
                    Some(own())
                }
            };
            assert!(
                preview_hidden(clip, panel, false, own(), covered),
                "point {pt:?}"
            );
        }
    }

    #[test]
    fn a_resized_panel_is_judged_against_its_new_rectangle() {
        let clip = r(0.0, 0.0, 400.0, 300.0);
        // fits, then the window shrinks below the panel: hidden at once, no stale decision
        assert!(!preview_hidden(
            clip,
            r(10.0, 10.0, 330.0, 190.0),
            false,
            own(),
            |_| None
        ));
        let smaller = r(0.0, 0.0, 300.0, 300.0);
        assert!(preview_hidden(
            smaller,
            r(10.0, 10.0, 330.0, 190.0),
            false,
            own(),
            |_| None
        ));
    }

    #[test]
    fn the_panel_in_pixels_follows_simulated_display_scales() {
        // 100 %, 125 %, 150 %, 200 % (the DPI of the real system is not changed; the conversion is the same arithmetic)
        for (ppp, w, h) in [
            (1.0_f32, 320, 180),
            (1.25, 400, 225),
            (1.5, 480, 270),
            (2.0, 640, 360),
        ] {
            let p = window_preview::panel_from_points((10.0, 10.0), (330.0, 190.0), ppp);
            assert_eq!((p.width(), p.height()), (w, h), "scale {ppp}");
        }
    }
}
