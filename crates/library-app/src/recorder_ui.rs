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

use std::io::{BufRead, Write as _};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::time::{Duration, Instant};

use capture_win::window_list::{self, ListOptions, ListScope, WindowEntry};
use eframe::egui;
use recording_core::source::{Availability, WindowIdentity};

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
    /// Not started: the reason in Polish (also shown as the state).
    Refused(String),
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
    /// The worker runs, but no picture of the source arrived yet.
    Starting,
    Recording,
    /// The source is lost; the worker waits up to the grace period and records nothing else.
    SourceLost {
        rejected_return: bool,
    },
    Stopping,
    /// Not started: the reason in Polish and the worker's detail.
    Refused {
        why: String,
        detail: String,
    },
    Ended {
        summary: String,
        ok: bool,
    },
}

impl RecState {
    /// The stable short name of the state (event log, accessibility text).
    pub fn key(&self) -> &'static str {
        match self {
            RecState::Idle => "idle",
            RecState::Starting => "starting",
            RecState::Recording => "recording",
            RecState::SourceLost { .. } => "source-lost",
            RecState::Stopping => "stopping",
            RecState::Refused { .. } => "refused",
            RecState::Ended { .. } => "ended",
        }
    }
}

enum WorkerMsg {
    Line(String),
    Exited(Option<i32>),
}

struct Session {
    stdin: Option<ChildStdin>,
    rx: Receiver<WorkerMsg>,
    /// Keeps the worker inside a Job object that kills it when this program ends.
    _job: proc_job::Job,
    /// What is recorded: a copy taken when the recording started (the list may change meanwhile).
    target: WindowEntry,
    out_dir: PathBuf,
    started: Instant,
    capturing_at: Option<Instant>,
    end_reason: Option<String>,
    exited: bool,
    /// Lines of the worker dropped because the UI did not take them in time (the reader never blocks the worker; review A5).
    dropped: Arc<AtomicU64>,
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
    notice: Option<String>,
    state: RecState,
    session: Option<Session>,
    worker_lines: Vec<String>,
    log: Option<std::fs::File>,
    log_events: usize,
    t0: Instant,
    run_no: u32,
    /// The last accepted hotkey command (burst protection).
    last_hotkey: Option<Instant>,
}

impl Recorder {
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
            session: None,
            worker_lines: Vec::new(),
            log,
            log_events: 0,
            t0: Instant::now(),
            run_no: 0,
            last_hotkey: None,
        }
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
            RecCommand::Toggle => match (&self.state, self.session.is_some()) {
                // a refusal whose worker has not exited yet is also a transition: a toggle must not turn it into a stop and hide the reason
                (RecState::Starting | RecState::Stopping, _) | (RecState::Refused { .. }, true) => {
                    return CommandOutcome::Ignored("ignored-transition");
                }
                (_, true) => RecCommand::Stop,
                (_, false) => RecCommand::Start,
            },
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
                            why: format!("Skrót klawiszowy: {why}"),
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
                    _ => CommandOutcome::Refused("Nagrywanie nie zostało rozpoczęte.".into()),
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
        std::thread::spawn(move || {
            let _ = tx.send(window_list::list_windows(&opt));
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
            self.notice = Some(
                "Wybrane okno zniknęło z listy lub zmieniło tożsamość — wybierz okno ponownie."
                    .into(),
            );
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
    fn start_blocker(&self) -> Option<String> {
        if self.session.is_some() {
            return Some("Trwa nagrywanie — najpierw je zatrzymaj.".into());
        }
        let Some(e) = self.selected_entry() else {
            return Some("Najpierw wybierz okno z listy.".into());
        };
        match &e.availability {
            Availability::Available => {}
            Availability::Hidden(w) | Availability::Unsupported(w) | Availability::Gone(w) => {
                return Some(format!("Tego okna nie można teraz nagrać: {w}."));
            }
        }
        if self.cfg.ffmpeg.as_ref().is_none_or(|p| !p.is_file()) {
            return Some("Brak FFmpeg dla nagrywania (--rec-ffmpeg).".into());
        }
        if self.worker_path().is_none_or(|p| !p.is_file()) {
            return Some("Brak programu nagrywającego (mf-rec-worker).".into());
        }
        None
    }

    fn start(&mut self, ctx: &egui::Context) {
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
        let now = window_list::describe(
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
                    None => "okno zostało zamknięte lub nie należy już do wybranego procesu",
                    Some(e) if e.identity != sel => "okno zmieniło tożsamość (klasa lub program)",
                    Some(_) => "okno jest teraz ukryte, zminimalizowane lub chronione",
                };
                self.selected = None;
                self.set_state(RecState::Refused {
                    why: format!(
                        "Wybór jest nieaktualny: {why}. Odśwież listę i wybierz okno ponownie."
                    ),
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
                why: "Nie można utworzyć folderu nagrań.".into(),
                detail: e.to_string(),
            });
            return;
        }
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
        let job = match proc_job::Job::new_kill_on_close() {
            Ok(j) => j,
            Err(code) => {
                self.set_state(RecState::Refused {
                    why: "Nie można przygotować procesu nagrywania.".into(),
                    detail: format!("job object: error {code}"),
                });
                return;
            }
        };
        let mut cmd = Command::new(&worker);
        cmd.args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = match proc_job::spawn_in_job(&job, &mut cmd) {
            Ok(c) => c,
            Err(e) => {
                self.set_state(RecState::Refused {
                    why: "Nie można uruchomić procesu nagrywania.".into(),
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
            target: fresh,
            out_dir,
            started: Instant::now(),
            capturing_at: None,
            end_reason: None,
            exited: false,
            dropped,
        });
        self.notice = None;
        self.set_state(RecState::Starting);
        self.event(
            "worker-started",
            &format!("\"pid\":{},\"hwnd\":{}", b.pid, b.hwnd),
        );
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
        if l.starts_with("CAPTURING") {
            if let Some(s) = self.session.as_mut() {
                s.capturing_at = Some(Instant::now());
            }
            if !stopping {
                self.set_state(RecState::Recording);
            }
        } else if l == "STATE lost" {
            if !stopping {
                self.set_state(RecState::SourceLost {
                    rejected_return: false,
                });
            }
        } else if l == "STATE active" {
            if !stopping {
                self.set_state(RecState::Recording);
            }
        } else if l == "STATE rejected-return" {
            if !stopping {
                self.set_state(RecState::SourceLost {
                    rejected_return: true,
                });
            }
        } else if let Some(rest) = l.strip_prefix("REFUSED ") {
            let (stage, why) = rest.split_once(':').unwrap_or((rest, ""));
            let stage_pl = match stage.trim() {
                "select" => "wybór",
                "authorize" => "autoryzacja",
                "start" => "uruchomienie przechwytywania",
                other => other,
            };
            self.set_state(RecState::Refused {
                why: format!("Nagrywanie nie zostało rozpoczęte (etap: {stage_pl})."),
                detail: why.trim().to_string(),
            });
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
            .capturing_at
            .map_or(0.0, |t| t.elapsed().as_secs_f64())
            .min(s.started.elapsed().as_secs_f64());
        let (summary, ok) = match (s.end_reason.as_deref(), code) {
            (Some("UserRequest"), Some(0)) => (
                format!(
                    "Nagrywanie zakończone (zatrzymane przez użytkownika). Plik: {}",
                    file.display()
                ),
                true,
            ),
            (Some("SourceGone"), _) => (
                format!(
                    "Nagrywanie zakończone: okno zostało utracone (zamknięte, ukryte lub zastąpione innym oknem) i nie wróciło w ciągu {} s. Nic innego nie zostało nagrane. Plik: {}",
                    GRACE_MS / 1000,
                    file.display()
                ),
                false,
            ),
            (Some(r), _) => (
                format!(
                    "Nagrywanie zakończone z błędem ({r}). Plik: {}",
                    file.display()
                ),
                false,
            ),
            (None, c) => (
                format!(
                    "Proces nagrywania zakończył się nieoczekiwanie (kod {}).",
                    c.map_or("?".to_string(), |c| c.to_string())
                ),
                false,
            ),
        };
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
            return;
        }
        self.take_list(ctx);
        if self.refresh_pending {
            self.refresh(ctx);
        }
        let mut open = true;
        let mut action: Option<Action> = None;
        let width = (ctx.content_rect().width() - 48.0).clamp(320.0, 640.0);
        egui::Window::new("Nagrywanie okna")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .constrain(true)
            .default_width(width)
            .show(ctx, |ui| action = self.body(ui));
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
            Some(Action::Start) => {
                self.command(RecCommand::Start, CommandOrigin::Button, ctx);
            }
            Some(Action::Stop) => {
                self.command(RecCommand::Stop, CommandOrigin::Button, ctx);
            }
            None => {}
        }
        if !open {
            self.toggle();
        }
    }

    fn status_text(&self) -> String {
        let target = self
            .session
            .as_ref()
            .map(|s| format!("{} — {}", s.target.title, s.target.app));
        match &self.state {
            RecState::Idle => "Stan nagrywania: Gotowe".into(),
            RecState::Starting => format!(
                "Stan nagrywania: Uruchamianie… (oczekiwanie na pierwszy obraz okna: {})",
                target.unwrap_or_default()
            ),
            RecState::Recording => format!(
                "Stan nagrywania: Nagrywanie — {}",
                target.unwrap_or_default()
            ),
            RecState::SourceLost { rejected_return } => {
                if *rejected_return {
                    format!(
                        "Stan nagrywania: Źródło utracone — okno wróciło jako INNE okno i nie jest nagrywane (koniec po {} s)",
                        GRACE_MS / 1000
                    )
                } else {
                    format!(
                        "Stan nagrywania: Źródło utracone — oczekiwanie na powrót tego samego okna (do {} s); nic innego nie jest nagrywane",
                        GRACE_MS / 1000
                    )
                }
            }
            RecState::Stopping => "Stan nagrywania: Zatrzymywanie…".into(),
            RecState::Refused { why, .. } => format!("Stan nagrywania: Odmowa — {why}"),
            RecState::Ended { summary, .. } => format!("Stan nagrywania: Zakończono — {summary}"),
        }
    }

    fn body(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        if let Err(e) = &self.cfg.scope {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                format!("Błędny zakres listy okien: {e}"),
            );
        }
        if matches!(self.cfg.scope, Ok(ListScope::OwnProcesses(_))) {
            ui.small("Tryb testowy: lista obejmuje wyłącznie okna wskazanych własnych procesów testowych.");
        }
        // what is being recorded: unmistakable while a session runs
        let status = self.status_text();
        let color = match self.state {
            RecState::Recording => egui::Color32::from_rgb(230, 70, 70),
            RecState::SourceLost { .. } | RecState::Refused { .. } => {
                egui::Color32::from_rgb(240, 170, 60)
            }
            _ => ui.visuals().text_color(),
        };
        ui.label(egui::RichText::new(status).color(color).strong());
        if let Some(s) = &self.session {
            ui.small(format!("Nagrywane okno: {}", s.target.distinguisher()));
        }
        if let RecState::Refused { detail, .. } = &self.state
            && !detail.is_empty()
        {
            ui.small(format!("Szczegóły: {detail}"));
        }
        if let Some(n) = &self.notice {
            ui.colored_label(egui::Color32::from_rgb(240, 170, 60), n);
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .button("Odśwież listę okien")
                .on_hover_text("Ponownie wyszukuje okna. Nie rozpoczyna nagrywania.")
                .clicked()
            {
                action = Some(Action::Refresh);
            }
            let blocker = self.start_blocker();
            let start = ui.add_enabled(
                blocker.is_none(),
                egui::Button::new("Rozpocznij nagrywanie"),
            );
            let start = match &blocker {
                Some(b) => start.on_disabled_hover_text(b),
                None => start.on_hover_text("Nagrywa wyłącznie wybrane okno (obraz, bez dźwięku)."),
            };
            if start.clicked() {
                action = Some(Action::Start);
            }
            let can_stop = self.session.as_ref().is_some_and(|s| s.stdin.is_some());
            if ui
                .add_enabled(can_stop, egui::Button::new("Zatrzymaj nagrywanie"))
                .clicked()
            {
                action = Some(Action::Stop);
            }
        });
        if let Some(b) = self.start_blocker()
            && self.session.is_none()
        {
            ui.small(b);
        }
        let sel_text = match self.selected_entry() {
            Some(e) => format!("Wybrane: {} — {} ({})", e.title, e.app, e.distinguisher()),
            None => "Wybrane: brak".into(),
        };
        ui.label(sel_text);
        ui.small(
            "Nagrywany jest tylko obraz wybranego okna — bez dźwięku, mikrofonu i dźwięku systemu.",
        );
        ui.separator();
        if self.listing.is_some() {
            ui.label("Wyszukiwanie okien…");
        } else {
            ui.label(format!("Okna ({}):", self.entries.len()));
        }
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (i, e) in self.entries.iter().enumerate() {
                    let selected = self.selected.as_ref() == Some(&e.identity);
                    let avail = match &e.availability {
                        Availability::Available => "dostępne".to_string(),
                        Availability::Hidden(w) => format!("niedostępne: {w}"),
                        Availability::Unsupported(w) => format!("nieobsługiwane: {w}"),
                        Availability::Gone(w) => format!("zamknięte: {w}"),
                    };
                    ui.horizontal(|ui| {
                        match self.textures.get(i).and_then(Option::as_ref) {
                            Some(t) => {
                                ui.add(
                                    egui::Image::new(t).fit_to_exact_size(egui::vec2(16.0, 16.0)),
                                );
                            }
                            None => {
                                ui.add_space(20.0);
                            }
                        }
                        // one line: the title, the application and what tells this window apart from others with the same title
                        let text =
                            format!("{} — {} · {} · {avail}", e.title, e.app, e.distinguisher());
                        if ui.selectable_label(selected, text).clicked() {
                            action = Some(Action::Select(i));
                        }
                    });
                }
                if self.entries.is_empty() {
                    ui.small("Brak okien do wyboru.");
                }
            });
        if !self.worker_lines.is_empty() {
            ui.collapsing("Komunikaty procesu nagrywania", |ui| {
                for l in &self.worker_lines {
                    ui.small(l);
                }
            });
        }
        action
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

enum Action {
    Refresh,
    Select(usize),
    Start,
    Stop,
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
    fn recording_is_shown_only_after_the_first_picture() {
        let mut r = Recorder::new(cfg());
        r.state = RecState::Starting;
        r.on_line("STARTED pid=1 size=640x360");
        assert_eq!(r.state, RecState::Starting, "STARTED is not a picture");
        r.on_line("AUTHORIZED policy=user-selected-window scope=\"x\"");
        assert_eq!(r.state, RecState::Starting);
        r.on_line("CAPTURING first-picture");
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
    fn a_refusal_is_shown_as_a_refusal_not_as_a_recording() {
        let mut r = Recorder::new(cfg());
        r.state = RecState::Starting;
        r.on_line("REFUSED authorize: this is not the window the user chose");
        assert!(
            matches!(r.state, RecState::Refused { ref why, ref detail } if why.contains("autoryzacja") && detail.contains("not the window"))
        );
        assert!(r.status_text().contains("Odmowa"));
    }

    #[test]
    fn start_needs_a_selection_of_an_available_window() {
        let r = Recorder::new(cfg());
        assert!(r.start_blocker().unwrap().contains("wybierz okno"));
    }

    #[test]
    fn the_hotkey_uses_the_button_contract_refuses_without_a_choice_and_ignores_bursts() {
        let ctx = egui::Context::default();
        let mut r = Recorder::new(cfg());
        // no window chosen: refused with the reason, the window opens, nothing is chosen or started
        let o = r.command(RecCommand::Toggle, CommandOrigin::Hotkey, &ctx);
        assert!(
            matches!(o, CommandOutcome::Refused(ref w) if w.contains("wybierz okno")),
            "{o:?}"
        );
        assert!(
            matches!(r.state, RecState::Refused { ref why, .. } if why.starts_with("Skrót klawiszowy"))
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
        // while starting or stopping the hotkey toggles nothing
        let mut s = Recorder::new(cfg());
        for st in [RecState::Starting, RecState::Stopping] {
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
