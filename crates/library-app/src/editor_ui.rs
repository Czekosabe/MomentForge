//! Editor mode of the library window (Phase 04-A): several ranges of one recording on a timeline, preview of the joined selection, independent
//! audio settings, and "Wytnij i zapisz" (stream-copy save with the real boundaries shown before anything is written).
//!
//! The window never edits the file it shows. The model (`edit_core`) is exact rational time and a non-destructive document; everything that can take
//! time runs on a worker thread: the container scan when the editor opens, and the save (progress from a one-slot mailbox, cancellable). The UI thread
//! only draws and handles input. Playback of the selection is steered by the player thread (`video::SetPlan`), which skips the rejected parts
//! without playing them.
//!
//! Texts shown to the user are Polish (the window's language); the code and comments are English.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};

use edit_core::edl::{Document, Editor, RangeId, SaveMode, SourceRef};
use edit_core::exact::{ExactSavePlan, plan_exact_save};
use edit_core::fastcut::SnapPolicy;
use edit_core::index::FrameLookup;
use edit_core::plan::{FastSavePlan, plan_fast_save};
use edit_core::recovery::{Finding, Registry};
use edit_core::savesafe::{CancelToken, Phase, Progress, SaveError, SaveOutcome};
use edit_core::time::{Rounding, Time};
use editor::describe::{
    PlanText, blocker_text, edit_error_text, exact_blocker_text, exact_plan_text, plan_text,
    save_error_text,
};
use editor::exact::{
    ExactEncoder, ExactReport, ExactSettings, HelperTools, exact_save, planned_format,
};
use editor::export::{ExportReport, ExportStatus, export_save};
use editor::isolated::{Isolation, helper_next_to_exe};
use editor::save::{Opened, SaveReport, fast_save_isolated, open_for_edit_isolated};
use export_core::plan::{ExportPlan, FileInput, TrackInput};
use player_ffmpeg::{Ffmpeg, FfmpegOptions, HwMode};

use crate::video::{Cmd as VCmd, Info};

const GREY: Color32 = Color32::from_gray(150);
const WARN: Color32 = Color32::from_rgb(230, 150, 80);
const RANGE_FILL: Color32 = Color32::from_rgb(60, 120, 200);
const RANGE_SEL: Color32 = Color32::from_rgb(90, 170, 255);
/// Pixels around a boundary in which a press grabs it.
const GRAB_PX: f32 = 9.0;
/// A requested position is shown instead of the player's (which lags by up to a refresh period) for this long.
const CURSOR_HINT: Duration = Duration::from_millis(400);

// ---- pure helpers (unit tested) ---------------------------------------------------------------------------------------------------------------

/// Parses `[[h:]m:]s[.fraction]` into an exact time (the fraction may have up to 9 digits and is kept exactly, not rounded to milliseconds).
pub fn parse_time(s: &str) -> Result<Time, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("pusty czas".into());
    }
    let (whole, frac) = match s.split_once(['.', ',']) {
        Some((w, f)) => (w, f),
        None => (s, ""),
    };
    if frac.len() > 9 || !frac.chars().all(|c| c.is_ascii_digit()) {
        return Err("ułamek sekundy: do 9 cyfr".into());
    }
    let parts: Vec<&str> = whole.split(':').collect();
    if parts.len() > 3
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) || p.len() > 6)
    {
        return Err("oczekiwano h:mm:ss.mmm, m:ss.mmm albo sekund".into());
    }
    let mut secs: i128 = 0;
    for p in &parts {
        secs = secs * 60 + p.parse::<i128>().map_err(|e| e.to_string())?;
    }
    let scale = 10_i128.pow(frac.len() as u32);
    let f = if frac.is_empty() {
        0
    } else {
        frac.parse::<i128>().map_err(|e| e.to_string())?
    };
    Time::new(secs * scale + f, scale).map_err(|e| e.to_string())
}

/// `h:mm:ss.mmm` (rounded to the nearest millisecond; the model keeps the exact value).
#[must_use]
pub fn format_time(t: Time) -> String {
    let hns = t.to_hns(Rounding::Nearest).unwrap_or(0).max(0);
    let ms = (hns + 5_000) / 10_000;
    format!(
        "{}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        (ms / 60_000) % 60,
        (ms / 1000) % 60,
        ms % 1000
    )
}

fn hns(t: Time) -> i64 {
    t.to_hns(Rounding::Nearest).unwrap_or(0)
}

fn from_secs_f64(s: f64) -> Time {
    Time::from_hns((s * 1e7).round() as i64)
}

/// File names of a save: `base.ext` for one joined clip, `base (i z n).ext` for separate clips.
#[must_use]
pub fn output_names(base: &str, ext: &str, mode: SaveMode, n: usize) -> Vec<String> {
    match mode {
        SaveMode::Joined => vec![format!("{base}.{ext}")],
        SaveMode::Separate => (1..=n)
            .map(|i| format!("{base} ({i} z {n}).{ext}"))
            .collect(),
    }
}

// ---- state ------------------------------------------------------------------------------------------------------------------------------------

/// The recording being edited, as the library knows it.
#[derive(Debug, Clone)]
pub struct ClipRef {
    /// Full path of the source file.
    pub path: PathBuf,
    /// File name.
    pub name: String,
    /// Library identity of the file.
    pub identity: String,
    /// Video codec as the library indexed it (`h264`, `hevc`, ...).
    pub codec: Option<String>,
}

/// What the app has to do after [`EditorUi::poll`].
#[derive(Debug, Default)]
pub struct PollOut {
    /// Open the clip in the player (with the editor's audio offsets, and FFmpeg when the codec needs it).
    pub open: Option<VCmd>,
    /// A save finished in this folder: rescan it so the new clips are indexed.
    pub rescan: Option<PathBuf>,
}

struct Loading {
    rx: Receiver<Result<Opened, String>>,
    cancel: Arc<AtomicBool>,
    started: Instant,
    clip: ClipRef,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Grab {
    Start,
    End,
}

/// What the user is asked to accept before anything is written.
enum ConfirmPlan {
    /// Stream copy (no re-encoding).
    Fast(FastSavePlan),
    /// Export: re-encoding with the chosen format, size, frame rate and quality mode (Phase 05-A).
    Export(Box<(ExactSavePlan, ExportPlan)>),
    /// Re-encoding to the frame.
    Exact(Box<ExactSavePlan>),
}

struct Confirm {
    plan: ConfirmPlan,
    text: PlanText,
    names: Vec<String>,
}

/// How the selection is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SaveKind {
    /// Packets are copied: fast, no quality loss, boundaries may move to key frames (shown).
    Fast,
    /// The picture is decoded, cut to the frame and encoded again (H.264 + AAC), slower; the pictures are the selected frames.
    Exact,
    /// Export with format, size, frame rate and quality / file-size choices (re-encoding).
    Export,
}

/// The finished save, of either kind.
enum Done {
    Fast(SaveReport),
    Exact(Result<ExactReport, String>),
    Export(Result<ExportReport, String>),
}

struct SaveRun {
    rx: Receiver<Box<Done>>,
    progress: Arc<Mutex<Progress>>,
    /// What an export is doing now (attempt, measured size); empty for the other kinds.
    status: Arc<Mutex<String>>,
    cancel: CancelToken,
    started: Instant,
}

struct Session {
    clip: ClipRef,
    /// The explicitly configured FFmpeg folder (the save loads its own handle on the worker thread).
    ffmpeg: Option<PathBuf>,
    opened: Arc<Opened>,
    ed: Editor,
    selected: Option<RangeId>,
    start_text: String,
    end_text: String,
    pending_in: Option<Time>,
    policy: SnapPolicy,
    kind: SaveKind,
    exact: ExactSettings,
    /// The export panel (choices and the facts of the source file).
    export: crate::export_ui::ExportPanel,
    /// Folder of the export files as typed (empty = the folder of the source file).
    export_dir: String,
    /// Folder of the registry of unfinished saves (recovery after a crash).
    registry_dir: Option<PathBuf>,
    preview_selection: bool,
    plan_sent: Vec<(i64, i64)>,
    tracks_sent: Vec<(f32, bool)>,
    drag: Option<(RangeId, Grab)>,
    base_name: String,
    confirm: Option<Confirm>,
    blockers: Vec<String>,
    save: Option<SaveRun>,
    result: Option<(bool, Vec<String>)>,
    msg: Option<String>,
    cursor: Option<(Time, Instant)>,
    last_scrub: Instant,
    /// Visible window of the timeline: (start seconds, span seconds).
    view: (f64, f64),
}

enum Stage {
    Closed,
    Loading(Box<Loading>),
    Open(Box<Session>),
}

/// The editor of the library window.
pub struct EditorUi {
    ffmpeg_dir: Option<PathBuf>,
    /// Registry of unfinished saves (`None`: not recorded, nothing to recover).
    registry_dir: Option<PathBuf>,
    /// What interrupted saves of earlier sessions left behind (found at start).
    unfinished: Vec<Finding>,
    stage: Stage,
    /// Last problem that stopped the editor from opening.
    pub notice: Option<String>,
}

impl EditorUi {
    /// `ffmpeg_dir`: the explicitly configured FFmpeg folder (`--ffmpeg-dir` or `MF_FFMPEG_DIR`); without it the editor cannot scan files.
    #[must_use]
    pub fn new(ffmpeg_dir: Option<PathBuf>, registry_dir: Option<PathBuf>) -> Self {
        let unfinished = registry_dir
            .as_deref()
            .and_then(|d| Registry::open(d).ok())
            .map(|r| editor::jobs::find_unfinished(&r))
            .unwrap_or_default()
            .into_iter()
            .filter(|f| !matches!(f, Finding::Active(_)))
            .collect();
        Self {
            ffmpeg_dir,
            registry_dir,
            unfinished,
            stage: Stage::Closed,
            notice: None,
        }
    }

    /// Leftovers of interrupted saves (earlier sessions) with a choice: remove the provably-own unfinished files, or leave everything.
    pub fn unfinished_ui(&mut self, ui: &mut egui::Ui) {
        if self.unfinished.is_empty() {
            return;
        }
        let abandoned = self
            .unfinished
            .iter()
            .filter(|f| matches!(f, Finding::Abandoned { .. }))
            .count();
        let mut choice: Option<bool> = None;
        ui.group(|ui| {
            ui.colored_label(
                WARN,
                format!(
                    "Poprzedni zapis został przerwany (np. zamknięciem programu): {} pozycji.",
                    self.unfinished.len()
                ),
            );
            for f in self.unfinished.iter().take(6) {
                ui.label(editor::jobs::describe(f));
            }
            ui.horizontal(|ui| {
                if abandoned > 0
                    && ui
                        .button("Usuń niedokończone pliki")
                        .on_hover_text("Usuwa tylko pliki tymczasowe tego programu z przerwanych zapisów. Nie ruszy niczego innego.")
                        .clicked()
                {
                    choice = Some(true);
                }
                if ui.button("Zostaw i ukryj").clicked() {
                    choice = Some(false);
                }
            });
        });
        if let Some(remove) = choice {
            self.resolve_unfinished(remove);
        }
    }

    fn resolve_unfinished(&mut self, remove: bool) {
        if let Some(reg) = self
            .registry_dir
            .as_deref()
            .and_then(|d| Registry::open(d).ok())
        {
            let found = editor::jobs::find_unfinished(&reg);
            let r = editor::jobs::clean_unfinished(&reg, &found, remove);
            self.notice = Some(format!(
                "Usunięto {} niedokończonych plików; pozostawiono {}.",
                r.removed_files.len(),
                r.kept.len()
            ));
        }
        self.unfinished.clear();
    }

    /// The FFmpeg folder, if one was configured.
    #[must_use]
    pub fn ffmpeg_dir(&self) -> Option<&Path> {
        self.ffmpeg_dir.as_deref()
    }

    /// True while the editor is loading or open.
    #[must_use]
    pub fn is_active(&self) -> bool {
        !matches!(self.stage, Stage::Closed)
    }

    /// True while a save runs (the window must not close the source meanwhile).
    #[must_use]
    pub fn saving(&self) -> bool {
        matches!(&self.stage, Stage::Open(s) if s.save.is_some())
    }

    /// Asks a running save to stop (the window was asked to close meanwhile). The worker removes its temporary file; the window can then be closed.
    pub fn cancel_save(&self) {
        if let Stage::Open(s) = &self.stage
            && let Some(run) = &s.save
        {
            run.cancel.cancel();
        }
    }

    /// Starts opening `clip` for editing: the container scan runs on a worker thread.
    pub fn begin(&mut self, ctx: &egui::Context, clip: ClipRef) {
        self.notice = None;
        let Some(dir) = self.ffmpeg_dir.clone() else {
            self.notice = Some("Edytor potrzebuje skonfigurowanego FFmpeg (eksperymentalny): uruchom okno z --ffmpeg-dir <folder z DLL> albo ustaw MF_FFMPEG_DIR.".into());
            return;
        };
        if self.saving() {
            self.notice = Some("Trwa zapis — poczekaj albo anuluj.".into());
            return;
        }
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (c2, path, ctx2) = (Arc::clone(&cancel), clip.path.clone(), ctx.clone());
        let spawned = std::thread::Builder::new()
            .name("mf-edit-scan".into())
            .spawn(move || {
                // the container is read by the media helper process (FFI-ISO-01): a crash or hang inside a demuxer cannot take the window down;
                // there is NO silent fall-back to reading the file in this process
                let r = helper_next_to_exe()
                    .ok_or_else(|| "Nie znaleziono mf-mediahelper.exe obok programu.".to_string())
                    .and_then(|h| {
                        std::fs::canonicalize(&dir)
                            .map(|d| Isolation::new(h, d))
                            .map_err(|e| format!("folder FFmpeg: {e}"))
                    })
                    .and_then(|iso| {
                        open_for_edit_isolated(&iso, &path, &|| c2.load(Ordering::Relaxed))
                    });
                let _ = tx.send(r);
                ctx2.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.stage = Stage::Loading(Box::new(Loading {
                    rx,
                    cancel,
                    started: Instant::now(),
                    clip,
                }))
            }
            Err(e) => self.notice = Some(format!("Nie można uruchomić wątku analizy: {e}")),
        }
    }

    /// Leaves the editor (refused while a save runs). Nothing is written; the document is dropped.
    pub fn close(&mut self) -> bool {
        match &self.stage {
            Stage::Open(s) if s.save.is_some() => return false,
            Stage::Loading(l) => l.cancel.store(true, Ordering::Relaxed),
            _ => {}
        }
        self.stage = Stage::Closed;
        true
    }

    /// Collects finished background work. Cheap; called every frame.
    pub fn poll(&mut self) -> PollOut {
        let mut out = PollOut::default();
        if let Stage::Loading(l) = &self.stage {
            match l.rx.try_recv() {
                Ok(Ok(opened)) => {
                    let clip = l.clip.clone();
                    let (mut s, cmd) = Session::new(clip, opened, self.ffmpeg_dir.as_deref());
                    s.registry_dir = self.registry_dir.clone();
                    out.open = Some(cmd);
                    self.stage = Stage::Open(Box::new(s));
                }
                Ok(Err(e)) => {
                    self.notice = Some(format!("Nie można otworzyć pliku do edycji: {e}"));
                    self.stage = Stage::Closed;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.notice = Some("Analiza pliku zakończyła się nieoczekiwanie.".into());
                    self.stage = Stage::Closed;
                }
            }
        }
        if let Stage::Open(s) = &mut self.stage {
            out.rescan = s.poll_save();
        }
        out
    }

    /// Draws the editor (a bottom panel) and applies the user's input. `info` is the player's state; commands for the player go through `send`.
    pub fn show(&mut self, ui: &mut egui::Ui, info: &Info, send: &mut dyn FnMut(VCmd)) {
        let mut close = false;
        match &mut self.stage {
            Stage::Closed => {}
            Stage::Loading(l) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!(
                        "Analiza kontenera „{}” ({:.0} s)…",
                        l.clip.name,
                        l.started.elapsed().as_secs_f32()
                    ));
                    if ui.button("Anuluj").clicked() {
                        close = true;
                    }
                });
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
            Stage::Open(s) => {
                if s.show(ui, info, send) {
                    close = true;
                }
            }
        }
        if close {
            let _ = self.close();
        }
    }
}

impl Session {
    fn new(clip: ClipRef, opened: Opened, ffmpeg: Option<&Path>) -> (Self, VCmd) {
        let p = &opened.prepared;
        let size = std::fs::metadata(&clip.path).map(|m| m.len()).unwrap_or(0);
        let source = SourceRef {
            identity: clip.identity.clone(),
            size,
            start: p.facts.video.first_pts(),
            end: p.facts.video.end_time(),
        };
        let doc = Document::new(source, p.track_ids());
        // audio offsets for the player: container timeline (100 ns); a track the scan could not place stays `None` (never a guessed 0)
        let offsets: Vec<Option<i64>> = p
            .audio_streams
            .iter()
            .map(|(id, _)| {
                p.facts
                    .audio
                    .iter()
                    .find(|a| a.id() == id)
                    .and_then(|a| (!a.packets().is_empty()).then(|| hns(a.packet_start(0))))
            })
            .collect();
        // H.264 keeps the Media Foundation path; anything else goes to the explicitly configured FFmpeg backend (no silent fallback)
        let h264 = clip.codec.as_deref() == Some("h264");
        let cmd = VCmd::Open {
            path: clip.path.to_string_lossy().into_owned(),
            max_out: crate::app::PREVIEW_MAX,
            tag: 0,
            ffmpeg: if h264 {
                None
            } else {
                ffmpeg.map(Path::to_path_buf)
            },
            audio_offsets: offsets,
        };
        let stem = clip
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "klip".into());
        let (first, end) = (p.facts.video.first_pts(), p.facts.video.end_time());
        let span = end
            .checked_sub(first)
            .map_or(1.0, Time::as_secs_f64)
            .max(0.001);
        let s = Session {
            clip,
            ffmpeg: ffmpeg.map(Path::to_path_buf),
            opened: Arc::new(opened),
            ed: Editor::new(doc),
            selected: None,
            start_text: String::new(),
            end_text: String::new(),
            pending_in: None,
            policy: SnapPolicy::Cover,
            kind: SaveKind::Fast,
            exact: ExactSettings::default(),
            export: crate::export_ui::ExportPanel::new(),
            export_dir: String::new(),
            registry_dir: None,
            preview_selection: true,
            plan_sent: Vec::new(),
            tracks_sent: Vec::new(),
            drag: None,
            base_name: format!("{stem} (cięcie)"),
            confirm: None,
            blockers: Vec::new(),
            save: None,
            result: None,
            msg: None,
            cursor: None,
            last_scrub: Instant::now(),
            view: (first.as_secs_f64(), span),
        };
        (s, cmd)
    }

    fn bounds(&self) -> (Time, Time) {
        let src = self.ed.doc().source();
        (src.start, src.end)
    }

    fn pos(&self, info: &Info) -> Time {
        match self.cursor {
            Some((t, at)) if at.elapsed() < CURSOR_HINT => t,
            _ => from_secs_f64(info.pos_s),
        }
    }

    /// The frame boundary nearest to `t` (an editing boundary is always the start of a frame; the end of the source is allowed too).
    fn snap(&self, t: Time) -> Time {
        let v = &self.opened.prepared.facts.video;
        let (lo, hi) = self.bounds();
        let t = if t < lo { lo } else { t };
        if t >= hi {
            return hi;
        }
        let next = v.first_at_or_after(t).map(|f| v.pts_time(f.decode_index));
        let prev = v.last_before(t).map(|f| v.pts_time(f.decode_index));
        match (prev, next) {
            (Some(p), Some(n)) => {
                let (dp, dn) = (t.checked_sub(p), n.checked_sub(t));
                match (dp, dn) {
                    (Some(a), Some(b)) if a < b => p,
                    _ => n,
                }
            }
            (Some(p), None) => {
                // after the last frame's start: the end of that frame is the boundary
                if t.checked_sub(p)
                    .zip(hi.checked_sub(t))
                    .is_some_and(|(a, b)| a < b)
                {
                    p
                } else {
                    hi
                }
            }
            (None, Some(n)) => n,
            (None, None) => lo,
        }
    }

    fn seek(&mut self, t: Time, send: &mut dyn FnMut(VCmd)) {
        let (lo, hi) = self.bounds();
        let t = if t < lo {
            lo
        } else if t > hi {
            hi
        } else {
            t
        };
        self.cursor = Some((t, Instant::now()));
        send(VCmd::Seek { t: hns(t), tag: 0 });
    }

    fn step_frame(&mut self, info: &Info, dir: i32, send: &mut dyn FnMut(VCmd)) {
        if info.playing {
            send(VCmd::Pause);
        }
        let t = self.pos(info);
        let v = &self.opened.prepared.facts.video;
        let rank = match v.frame_in_effect(t) {
            FrameLookup::BeforeFirst => 0,
            FrameLookup::Frame(f) => {
                if dir > 0 {
                    f.rank + 1
                } else {
                    f.rank.saturating_sub(1)
                }
            }
            FrameLookup::PastEnd(f) => {
                if dir > 0 {
                    f.rank
                } else {
                    f.rank.saturating_sub(1)
                }
            }
        };
        let last = v.len().saturating_sub(1);
        if let Some(f) = v.frame_by_rank(rank.min(last)) {
            let tt = v.pts_time(f.decode_index);
            self.seek(tt, send);
        }
    }

    fn apply<R>(
        &mut self,
        f: impl FnOnce(&mut Document) -> Result<R, edit_core::edl::EditError>,
    ) -> Option<R> {
        match self.ed.apply(f) {
            Ok(r) => {
                self.msg = None;
                self.result = None;
                Some(r)
            }
            Err(e) => {
                self.msg = Some(format!("Nie można: {}", edit_error_text(&e)));
                None
            }
        }
    }

    fn add_at_cursor(&mut self, info: &Info) {
        let start = self.snap(self.pos(info));
        let want = self.snap(start.checked_add(Time::from_secs(5)).unwrap_or(start));
        let gap = self
            .ed
            .doc()
            .free_gaps()
            .into_iter()
            .find(|g| g.start() <= start && start < g.end());
        let Some(g) = gap else {
            self.msg = Some(
                "W tym miejscu jest już wybrany zakres — ustaw kursor w wolnym miejscu.".into(),
            );
            return;
        };
        let end = if want < g.end() { want } else { g.end() };
        if let Some(id) = self.apply(|d| d.add(start, end)) {
            self.selected = Some(id);
        }
    }

    fn selected_range(&self) -> Option<(usize, edit_core::range::TimeRange)> {
        let id = self.selected?;
        let i = self.ed.doc().ranges().iter().position(|e| e.id == id)?;
        Some((i, self.ed.doc().ranges()[i].range))
    }

    // ---- keyboard ----------------------------------------------------------------------------------------------------------------------------

    fn keys(&mut self, ctx: &egui::Context, info: &Info, send: &mut dyn FnMut(VCmd)) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let take =
            |ctx: &egui::Context, m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if take(ctx, Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
            || take(ctx, Modifiers::COMMAND, Key::Y)
        {
            self.ed.redo();
        } else if take(ctx, Modifiers::COMMAND, Key::Z) {
            self.ed.undo();
        }
        if take(ctx, Modifiers::NONE, Key::Space) {
            send(if info.playing {
                VCmd::Pause
            } else {
                VCmd::Play
            });
        }
        if take(ctx, Modifiers::NONE, Key::ArrowLeft) {
            self.step_frame(info, -1, send);
        }
        if take(ctx, Modifiers::NONE, Key::ArrowRight) {
            self.step_frame(info, 1, send);
        }
        if take(ctx, Modifiers::SHIFT, Key::ArrowLeft) {
            let t = self
                .pos(info)
                .checked_sub(Time::from_secs(1))
                .unwrap_or(Time::ZERO);
            let t = self.snap(t);
            self.seek(t, send);
        }
        if take(ctx, Modifiers::SHIFT, Key::ArrowRight) {
            let t = self
                .pos(info)
                .checked_add(Time::from_secs(1))
                .unwrap_or(Time::ZERO);
            let t = self.snap(t);
            self.seek(t, send);
        }
        if take(ctx, Modifiers::NONE, Key::A) {
            self.add_at_cursor(info);
        }
        if take(ctx, Modifiers::NONE, Key::I) {
            self.pending_in = Some(self.snap(self.pos(info)));
            self.msg =
                Some("Początek zaznaczony — przejdź dalej i naciśnij O, aby dodać zakres.".into());
        }
        if take(ctx, Modifiers::NONE, Key::O) {
            let t = self.snap(self.pos(info));
            if let Some(a) = self.pending_in.take() {
                if let Some(id) = self.apply(|d| d.add(a, t)) {
                    self.selected = Some(id);
                }
            } else if let Some(id) = self.selected {
                self.apply(|d| d.set_end(id, t));
            }
        }
        if take(ctx, Modifiers::NONE, Key::Delete)
            && let Some(id) = self.selected.take()
        {
            self.apply(|d| d.remove_range(id).map(|_| ()));
        }
        if take(ctx, Modifiers::NONE, Key::Escape) {
            if self.drag.is_some() {
                self.ed.end_gesture(false);
                self.drag = None;
            }
            self.pending_in = None;
        }
        if take(ctx, Modifiers::NONE, Key::Home) {
            let (lo, hi) = self.bounds();
            self.view = (
                lo.as_secs_f64(),
                hi.checked_sub(lo).map_or(1.0, Time::as_secs_f64),
            );
        }
    }

    // ---- drawing -----------------------------------------------------------------------------------------------------------------------------

    /// Returns true when the user asks to leave the editor.
    fn show(&mut self, ui: &mut egui::Ui, info: &Info, send: &mut dyn FnMut(VCmd)) -> bool {
        let mut leave = false;
        let ctx = ui.ctx().clone();
        self.keys(&ctx, info, send);
        self.sync_player(info, send);
        ui.horizontal(|ui| {
            ui.heading("Edytor zakresów");
            ui.add(
                egui::Label::new(egui::RichText::new(self.clip.name.as_str()).strong()).truncate(),
            );
            if ui
                .add_enabled(self.save.is_none(), egui::Button::new("Zamknij edytor"))
                .clicked()
            {
                leave = true;
            }
            if !info.backend.is_empty() {
                ui.colored_label(GREY, format!("podgląd: {}", info.backend));
            }
        });
        for n in &self.opened.prepared.notes {
            ui.colored_label(GREY, n);
        }
        self.transport(ui, info, send);
        self.timeline(ui, info, send);
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.colored_label(
                    GREY,
                    "Skróty: Spacja odtwarzanie · ←/→ klatka · Shift+←/→ 1 s · A dodaj zakres (5 s) · I/O początek/koniec · Delete usuń zakres · Ctrl+Z/Y · Home pełny widok · kółko myszy: powiększenie",
                );
                self.ranges_table(ui, info, send);
                ui.separator();
                self.tracks_panel(ui);
                ui.separator();
                self.save_panel(ui, &ctx);
            });
        self.dialogs(&ctx);
        if info.playing || self.save.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        leave
    }

    /// Keeps the player in step with the document: the preview plan and the per-track preview mute/gain.
    fn sync_player(&mut self, info: &Info, send: &mut dyn FnMut(VCmd)) {
        let want: Vec<(i64, i64)> = if self.preview_selection {
            self.ed
                .doc()
                .ranges()
                .iter()
                .map(|e| (hns(e.range.start()), hns(e.range.end())))
                .collect()
        } else {
            Vec::new()
        };
        if want != self.plan_sent {
            send(VCmd::SetPlan(want.clone()));
            self.plan_sent = want;
        }
        if info.open && info.tracks.len() == self.ed.doc().tracks().len() {
            let want: Vec<(f32, bool)> = self
                .ed
                .doc()
                .tracks()
                .iter()
                .map(|t| (t.preview_gain, t.preview_muted))
                .collect();
            if want != self.tracks_sent {
                for (i, (g, m)) in want.iter().enumerate() {
                    if self.tracks_sent.get(i) != Some(&(*g, *m)) {
                        send(VCmd::SetTrack {
                            index: i,
                            gain: *g,
                            muted: *m,
                        });
                    }
                }
                self.tracks_sent = want;
            }
        }
    }

    fn transport(&mut self, ui: &mut egui::Ui, info: &Info, send: &mut dyn FnMut(VCmd)) {
        let pos = self.pos(info);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(info.open, egui::Button::new("< klatka"))
                .on_hover_text("Strzałka w lewo")
                .clicked()
            {
                self.step_frame(info, -1, send);
            }
            if ui
                .add_enabled(
                    info.open,
                    egui::Button::new(if info.playing { "Pauza" } else { "Odtwarzaj" }),
                )
                .on_hover_text("Spacja")
                .clicked()
            {
                send(if info.playing {
                    VCmd::Pause
                } else {
                    VCmd::Play
                });
            }
            if ui
                .add_enabled(info.open, egui::Button::new("klatka >"))
                .on_hover_text("Strzałka w prawo")
                .clicked()
            {
                self.step_frame(info, 1, send);
            }
            ui.monospace(format!(
                "{} / {}",
                format_time(pos),
                format_time(self.bounds().1)
            ));
            ui.separator();
            ui.label("Podgląd:");
            ui.radio_value(&mut self.preview_selection, false, "oryginał");
            ui.radio_value(
                &mut self.preview_selection,
                true,
                "wybrane zakresy (bez odrzuconych części)",
            );
            ui.separator();
            if ui
                .add_enabled(self.ed.can_undo(), egui::Button::new("Cofnij"))
                .on_hover_text("Ctrl+Z")
                .clicked()
            {
                self.ed.undo();
            }
            if ui
                .add_enabled(self.ed.can_redo(), egui::Button::new("Ponów"))
                .on_hover_text("Ctrl+Y / Ctrl+Shift+Z")
                .clicked()
            {
                self.ed.redo();
            }
        });
        if info.plan_jumps > 0 && self.preview_selection {
            ui.colored_label(
                GREY,
                format!(
                    "Pominięto odrzucone części {} razy od otwarcia.",
                    info.plan_jumps
                ),
            );
        }
        if let Some(e) = &info.error {
            ui.colored_label(WARN, format!("Odtwarzacz: {e}"));
        }
    }

    fn timeline(&mut self, ui: &mut egui::Ui, info: &Info, send: &mut dyn FnMut(VCmd)) {
        let (lo, hi) = self.bounds();
        let full = hi.checked_sub(lo).map_or(1.0, Time::as_secs_f64).max(0.001);
        let h = 78.0;
        let (resp, painter) =
            ui.allocate_painter(Vec2::new(ui.available_width(), h), Sense::click_and_drag());
        let rect = resp.rect;
        let (v0, vspan) = self.view;
        let x_of = |t: f64| rect.min.x + ((t - v0) / vspan) as f32 * rect.width();
        let t_of = |x: f32| v0 + f64::from((x - rect.min.x) / rect.width().max(1.0)) * vspan;
        painter.rect_filled(rect, 2.0, Color32::from_gray(28));
        // ruler: about one label per 110 px at a round step
        let step = [
            0.1, 0.5, 1.0, 5.0, 10.0, 30.0, 60.0, 300.0, 600.0, 1800.0, 3600.0,
        ]
        .into_iter()
        .find(|s| s / vspan * f64::from(rect.width()) >= 110.0)
        .unwrap_or(3600.0);
        let mut k = (v0 / step).ceil();
        while k * step <= v0 + vspan {
            let x = x_of(k * step);
            painter.line_segment(
                [Pos2::new(x, rect.min.y), Pos2::new(x, rect.min.y + 8.0)],
                Stroke::new(1.0, GREY),
            );
            painter.text(
                Pos2::new(x + 3.0, rect.min.y + 1.0),
                Align2::LEFT_TOP,
                format_time(from_secs_f64(k * step)),
                FontId::monospace(10.0),
                GREY,
            );
            k += 1.0;
        }
        // ranges
        let band = Rect::from_min_max(
            Pos2::new(rect.min.x, rect.min.y + 24.0),
            Pos2::new(rect.max.x, rect.max.y - 6.0),
        );
        for e in self.ed.doc().ranges() {
            let (a, b) = (
                x_of(e.range.start().as_secs_f64()),
                x_of(e.range.end().as_secs_f64()),
            );
            let r = Rect::from_min_max(
                Pos2::new(a.max(band.min.x), band.min.y),
                Pos2::new(b.min(band.max.x), band.max.y),
            );
            if r.width() <= 0.0 {
                continue;
            }
            let sel = self.selected == Some(e.id);
            painter.rect_filled(r, 2.0, if sel { RANGE_SEL } else { RANGE_FILL });
            painter.rect_stroke(
                r,
                2.0,
                Stroke::new(if sel { 2.0 } else { 1.0 }, Color32::WHITE),
                StrokeKind::Inside,
            );
            for x in [a, b] {
                if x >= band.min.x - 1.0 && x <= band.max.x + 1.0 {
                    painter.line_segment(
                        [
                            Pos2::new(x, band.min.y - 2.0),
                            Pos2::new(x, band.max.y + 2.0),
                        ],
                        Stroke::new(3.0, Color32::WHITE),
                    );
                }
            }
        }
        if let Some(t) = self.pending_in {
            let x = x_of(t.as_secs_f64());
            painter.line_segment(
                [Pos2::new(x, band.min.y - 6.0), Pos2::new(x, band.max.y)],
                Stroke::new(2.0, Color32::from_rgb(120, 220, 120)),
            );
        }
        // playhead
        let px = x_of(self.pos(info).as_secs_f64());
        if px >= rect.min.x && px <= rect.max.x {
            painter.line_segment(
                [Pos2::new(px, rect.min.y), Pos2::new(px, rect.max.y)],
                Stroke::new(2.0, Color32::from_rgb(255, 90, 90)),
            );
        }
        // zoom with the wheel around the pointer; scroll sideways = pan
        if resp.hovered() {
            let (scroll, pointer) = ui.input(|i| (i.smooth_scroll_delta, i.pointer.hover_pos()));
            if scroll.y.abs() > 0.5 {
                let anchor = pointer.map_or(v0 + vspan / 2.0, |p| t_of(p.x));
                let factor = (1.0 - f64::from(scroll.y) * 0.002).clamp(0.5, 2.0);
                let span = (vspan * factor).clamp(0.5_f64.min(full), full);
                let start = (anchor - (anchor - v0) * (span / vspan)).clamp(
                    lo.as_secs_f64(),
                    (lo.as_secs_f64() + full - span).max(lo.as_secs_f64()),
                );
                self.view = (start, span);
            } else if scroll.x.abs() > 0.5 {
                let start = (v0 - f64::from(scroll.x) / f64::from(rect.width()) * vspan).clamp(
                    lo.as_secs_f64(),
                    (lo.as_secs_f64() + full - vspan).max(lo.as_secs_f64()),
                );
                self.view = (start, vspan);
            }
        }
        // grab a boundary / click-select / scrub
        let near = |x: f32, ed: &Editor| -> Option<(RangeId, Grab)> {
            let mut best: Option<(f32, RangeId, Grab)> = None;
            for e in ed.doc().ranges() {
                for (g, t) in [(Grab::Start, e.range.start()), (Grab::End, e.range.end())] {
                    let d = (x_of(t.as_secs_f64()) - x).abs();
                    if d <= GRAB_PX && best.is_none_or(|b| d < b.0) {
                        best = Some((d, e.id, g));
                    }
                }
            }
            best.map(|(_, id, g)| (id, g))
        };
        if resp.drag_started()
            && let Some(p) = resp.interact_pointer_pos()
            && let Some(g) = near(p.x, &self.ed)
        {
            self.ed.begin_gesture();
            self.selected = Some(g.0);
            self.drag = Some(g);
        }
        if let (Some((id, g)), Some(p)) = (self.drag, resp.interact_pointer_pos()) {
            let t = self.snap(from_secs_f64(t_of(p.x)));
            // a refused position (it would cross a neighbour or the other boundary) keeps the last valid one
            let r = self.ed.apply(|d| {
                if g == Grab::Start {
                    d.set_start(id, t)
                } else {
                    d.set_end(id, t)
                }
            });
            self.msg = r
                .err()
                .map(|e| format!("Nie można: {}", edit_error_text(&e)));
            if info.open && self.last_scrub.elapsed() > Duration::from_millis(120) {
                self.last_scrub = Instant::now();
                self.seek(t, send);
            }
        } else if self.drag.is_none()
            && (resp.dragged() || resp.clicked())
            && let Some(p) = resp.interact_pointer_pos()
        {
            // click: select the range under the pointer and move the playhead; drag: scrub
            let t = from_secs_f64(t_of(p.x));
            if resp.clicked() {
                self.selected = self
                    .ed
                    .doc()
                    .ranges()
                    .iter()
                    .find(|e| e.range.contains(t))
                    .map(|e| e.id);
            }
            if resp.clicked() || self.last_scrub.elapsed() > Duration::from_millis(80) {
                self.last_scrub = Instant::now();
                let t = self.snap(t);
                self.seek(t, send);
            }
        }
        if resp.drag_stopped() && self.drag.take().is_some() {
            self.ed.end_gesture(true);
            self.result = None;
        }
        if resp.hovered() || self.drag.is_some() {
            let hover = ui
                .input(|i| i.pointer.hover_pos())
                .or_else(|| resp.interact_pointer_pos());
            if let Some(p) = hover {
                let over_edge = self.drag.is_some() || near(p.x, &self.ed).is_some();
                ui.ctx().set_cursor_icon(if over_edge {
                    egui::CursorIcon::ResizeHorizontal
                } else {
                    egui::CursorIcon::PointingHand
                });
            }
        }
    }

    fn ranges_table(&mut self, ui: &mut egui::Ui, info: &Info, send: &mut dyn FnMut(VCmd)) {
        let n = self.ed.doc().len();
        let total = self.ed.doc().total_duration();
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Zakresy: {n}"));
            ui.label(format!("łączny czas wyniku: {}", format_time(total)));
            if ui.button("Dodaj zakres w kursorze (A)").clicked() {
                self.add_at_cursor(info);
            }
            if ui
                .add_enabled(
                    self.selected.is_some(),
                    egui::Button::new("Usuń zaznaczony (Delete)"),
                )
                .clicked()
                && let Some(id) = self.selected.take()
            {
                self.apply(|d| d.remove_range(id).map(|_| ()));
            }
            if ui
                .add_enabled(n > 0, egui::Button::new("Usuń wszystkie"))
                .clicked()
            {
                self.apply(|d| {
                    d.clear_ranges();
                    Ok(())
                });
                self.selected = None;
            }
        });
        if let Some(m) = &self.msg {
            ui.colored_label(WARN, m);
        }
        if n == 0 {
            ui.colored_label(GREY, "Brak zakresów. Ustaw kursor i naciśnij „Dodaj zakres” (A) albo I … O. Żaden fragment nie jest zapisywany, dopóki go nie wybierzesz.");
        }
        let rows: Vec<_> = self.ed.doc().ranges().to_vec();
        for (i, e) in rows.iter().enumerate() {
            let sel = self.selected == Some(e.id);
            let label = format!(
                "#{}  {} → {}   ({})",
                i + 1,
                format_time(e.range.start()),
                format_time(e.range.end()),
                format_time(e.range.duration())
            );
            if ui.selectable_label(sel, label).clicked() {
                self.selected = Some(e.id);
                self.seek(e.range.start(), send);
            }
        }
        // exact time entry for the selected range (kept in sync with the document unless a field is being edited)
        if let Some((i, r)) = self.selected_range() {
            let id = rows[i].id;
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Zakres #{}:", i + 1));
                ui.label("początek");
                let a = ui.add(
                    egui::TextEdit::singleline(&mut self.start_text)
                        .desired_width(110.0)
                        .font(FontId::monospace(13.0)),
                );
                ui.label("koniec");
                let b = ui.add(
                    egui::TextEdit::singleline(&mut self.end_text)
                        .desired_width(110.0)
                        .font(FontId::monospace(13.0)),
                );
                if !a.has_focus() && !b.has_focus() {
                    self.start_text = format_time(r.start());
                    self.end_text = format_time(r.end());
                }
                if a.lost_focus() && self.start_text != format_time(r.start()) {
                    match parse_time(&self.start_text) {
                        Ok(t) => {
                            self.apply(|d| d.set_start(id, t));
                        }
                        Err(e) => self.msg = Some(format!("Początek: {e}")),
                    }
                }
                if b.lost_focus() && self.end_text != format_time(r.end()) {
                    match parse_time(&self.end_text) {
                        Ok(t) => {
                            self.apply(|d| d.set_end(id, t));
                        }
                        Err(e) => self.msg = Some(format!("Koniec: {e}")),
                    }
                }
                let here = self.snap(self.pos(info));
                if ui
                    .button("Początek tu")
                    .on_hover_text("Ustaw początek na klatce pod kursorem")
                    .clicked()
                {
                    self.apply(|d| d.set_start(id, here));
                }
                if ui
                    .button("Koniec tu")
                    .on_hover_text("Ustaw koniec na klatce pod kursorem (koniec wyłączny)")
                    .clicked()
                {
                    self.apply(|d| d.set_end(id, here));
                }
            });
            ui.colored_label(GREY, "Czas: [g:]mm:ss.mmm albo sekundy; wartość jest zapisywana dokładnie. Przy szybkim cięciu granice zostaną dopasowane do klatek kluczowych — zobaczysz to przed zapisem.");
        }
    }

    fn tracks_panel(&mut self, ui: &mut egui::Ui) {
        let tracks = self.ed.doc().tracks().to_vec();
        ui.strong(format!("Ścieżki audio: {}", tracks.len()));
        if tracks.is_empty() {
            ui.colored_label(GREY, "Plik nie ma ścieżek audio.");
            return;
        }
        ui.colored_label(GREY, "Wyciszenie dotyczy tylko podglądu. „W zapisie” decyduje, czy ścieżka trafi do pliku (domyślnie zostają wszystkie oryginalne ścieżki, bez miksowania).");
        let first = self.opened.prepared.facts.video.first_pts();
        for (i, t) in tracks.into_iter().enumerate() {
            let off = self
                .opened
                .prepared
                .facts
                .audio
                .iter()
                .find(|a| a.id() == t.id)
                .and_then(|a| (!a.packets().is_empty()).then(|| a.packet_start(0)))
                .and_then(|s| s.checked_sub(first))
                .map_or("położenie nieznane".to_string(), |d| {
                    format!(
                        "pierwszy pakiet: {:+} ms względem obrazu",
                        (hns(d) as f64 / 1e4).round() as i64
                    )
                });
            let (mut muted, mut gain, mut inc, mut bake) = (
                t.preview_muted,
                t.preview_gain,
                t.include_in_output,
                t.bake_gain,
            );
            let mut gesture_start = false;
            let mut gesture_end = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(format!("Ścieżka {}", i + 1)).strong())
                    .on_hover_text(format!("identyfikator w pliku: {}", t.id));
                ui.colored_label(GREY, &off);
                let m = ui.checkbox(&mut muted, "wycisz w podglądzie");
                let g = ui.add(egui::Slider::new(&mut gain, 0.0..=2.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
                gesture_start |= g.drag_started();
                gesture_end |= g.drag_stopped();
                let i = ui.checkbox(&mut inc, "w zapisie");
                let b = ui.checkbox(&mut bake, "wtop głośność").on_hover_text("Wymaga ponownego kodowania (zapis dokładny, Faza 04-B) — blokuje szybki zapis.");
                if m.changed() {
                    self.apply(|d| d.set_preview_muted(&t.id, muted));
                }
                if g.changed() {
                    self.apply(|d| d.set_preview_gain(&t.id, gain));
                }
                if i.changed() {
                    self.apply(|d| d.set_include_in_output(&t.id, inc));
                }
                if b.changed() {
                    self.apply(|d| d.set_bake_gain(&t.id, bake));
                }
            });
            if gesture_start {
                self.ed.begin_gesture();
            }
            if gesture_end {
                self.ed.end_gesture(true);
            }
        }
    }

    fn save_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.strong("Zapis");
        if let Some(run) = &self.save {
            let p = run.progress.lock().map(|g| *g).unwrap_or(Progress {
                file: 0,
                files: 1,
                phase: Phase::Writing,
                fraction: 0.0,
            });
            let phase = match p.phase {
                Phase::Writing => "zapis",
                Phase::Verifying => "weryfikacja",
                Phase::Publishing => "publikacja",
            };
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::ProgressBar::new(p.fraction.clamp(0.0, 1.0))
                        .desired_width(260.0)
                        .text(format!("plik {} z {} · {phase}", p.file + 1, p.files)),
                );
                ui.label(format!("{:.0} s", run.started.elapsed().as_secs_f32()));
                if ui.button("Anuluj zapis").clicked() {
                    run.cancel.cancel();
                }
            });
            if let Ok(s) = run.status.lock()
                && !s.is_empty()
            {
                ui.colored_label(GREY, s.as_str());
            }
            return;
        }
        let mode = self.ed.doc().mode();
        ui.horizontal_wrapped(|ui| {
            let mut m = mode;
            ui.radio_value(
                &mut m,
                SaveMode::Joined,
                "jeden klip ze wszystkich zakresów",
            );
            ui.radio_value(&mut m, SaveMode::Separate, "osobny klip z każdego zakresu");
            if m != mode {
                self.apply(|d| {
                    d.set_mode(m);
                    Ok(())
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(
                &mut self.kind,
                SaveKind::Fast,
                "szybki zapis (kopiowanie, bez ponownego kodowania)",
            )
            .on_hover_text("Bez utraty jakości i bardzo szybko, ale granice mogą przesunąć się do klatki kluczowej — pokażę o ile.");
            ui.radio_value(
                &mut self.kind,
                SaveKind::Exact,
                "dokładny zapis (do klatki, z ponownym kodowaniem H.264 + AAC)",
            )
            .on_hover_text("Obraz jest dekodowany, przycięty do wybranych klatek i kodowany ponownie: wolniej, jakość zbliżona, nie identyczna.");
            ui.radio_value(
                &mut self.kind,
                SaveKind::Export,
                "eksport (format, rozmiar, klatki, jakość lub limit rozmiaru pliku)",
            )
            .on_hover_text("Ponowne kodowanie z wybranymi parametrami; przy limicie rozmiaru plik jest mierzony po zapisie i nie zostanie opublikowany, jeśli jest większy.");
        });
        if self.kind == SaveKind::Export {
            self.export.ensure_probe(
                ctx,
                self.ffmpeg.clone(),
                &self.opened,
                self.clip.path.clone(),
            );
            self.export.poll();
            ui.ctx().request_repaint_after(Duration::from_millis(200));
            self.export.ui(ui);
        }
        if self.kind == SaveKind::Export {
            // nothing more here: the export panel above holds every choice
        } else if self.kind == SaveKind::Fast {
            ui.horizontal_wrapped(|ui| {
                ui.label("Gdy granica nie wypada na klatce kluczowej:");
                ui.radio_value(
                    &mut self.policy,
                    SnapPolicy::Cover,
                    "obejmij wybrany zakres (dłuższy)",
                );
                ui.radio_value(
                    &mut self.policy,
                    SnapPolicy::Inside,
                    "zostań wewnątrz (krótszy)",
                );
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label("Koder obrazu:");
                ui.radio_value(
                    &mut self.exact.encoder,
                    ExactEncoder::Nvenc,
                    "NVIDIA (sprzętowy)",
                );
                ui.radio_value(
                    &mut self.exact.encoder,
                    ExactEncoder::MediaFoundation,
                    "Media Foundation",
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Jakość (niżej = lepiej):");
                ui.add(egui::Slider::new(&mut self.exact.quality, 12..=32));
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Nazwa:");
            ui.add(egui::TextEdit::singleline(&mut self.base_name).desired_width(260.0));
            if self.kind == SaveKind::Export {
                ui.label("Folder:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.export_dir)
                        .hint_text("(folder pliku źródłowego)")
                        .desired_width(300.0),
                );
            } else {
                ui.colored_label(
                    GREY,
                    format!(
                        "zapis do folderu pliku źródłowego: {}",
                        self.clip
                            .path
                            .parent()
                            .map_or(String::new(), |p| p.display().to_string())
                    ),
                );
            }
        });
        if ui
            .add_enabled(
                !self.ed.doc().is_empty(),
                egui::Button::new("Wytnij i zapisz…"),
            )
            .on_hover_text("Najpierw pokaże dokładnie, co zostanie zapisane.")
            .clicked()
        {
            self.prepare_save();
        }
        for b in &self.blockers {
            ui.colored_label(WARN, b);
        }
        if let Some((ok, lines)) = &self.result {
            let col = if *ok {
                Color32::from_rgb(120, 200, 120)
            } else {
                WARN
            };
            for l in lines {
                ui.colored_label(col, l);
            }
        }
        let _ = ctx;
    }

    fn prepare_save(&mut self) {
        self.blockers.clear();
        self.result = None;
        let doc = self.ed.doc();
        let ext = self.clip.path.extension().map_or_else(
            || self.opened.prepared.out_format.to_string(),
            |e| e.to_string_lossy().to_lowercase(),
        );
        match self.kind {
            SaveKind::Fast => match plan_fast_save(doc, &self.opened.prepared.facts, self.policy) {
                Err(bl) => self.blockers = bl.iter().map(blocker_text).collect(),
                Ok(plan) => {
                    let names =
                        output_names(self.base_name.trim(), &ext, doc.mode(), plan.files.len());
                    let text = plan_text(&plan);
                    self.confirm = Some(Confirm {
                        plan: ConfirmPlan::Fast(plan),
                        text,
                        names,
                    });
                }
            },
            SaveKind::Export => self.prepare_export(&ext),
            SaveKind::Exact => {
                let prep = &self.opened.prepared;
                match plan_exact_save(doc, &prep.facts.video, &prep.track_ids()) {
                    Err(bl) => self.blockers = bl.iter().map(exact_blocker_text).collect(),
                    Ok(plan) => match planned_format(prep, &plan, &self.exact) {
                        Err(u) => self.blockers = vec![u.to_string()],
                        Ok(fmt) => {
                            let names = output_names(
                                self.base_name.trim(),
                                &ext,
                                doc.mode(),
                                plan.files.len(),
                            );
                            let text = exact_plan_text(&plan, &fmt, &self.exact);
                            self.confirm = Some(Confirm {
                                plan: ConfirmPlan::Exact(Box::new(plan)),
                                text,
                                names,
                            });
                        }
                    },
                }
            }
        }
    }

    /// The plan of an export: the request from the panel, the source facts, the capability table and the selection → the numbers the person confirms.
    fn prepare_export(&mut self, ext_fallback: &str) {
        let doc = self.ed.doc();
        let prep = &self.opened.prepared;
        let request = match self.export.build_request() {
            Ok(r) => r,
            Err(e) => {
                self.blockers = vec![e];
                return;
            }
        };
        let Some(source) = self.export.source().cloned() else {
            self.blockers = vec!["Parametry pliku źródłowego nie są jeszcze znane — poczekaj chwilę i spróbuj ponownie.".into()];
            return;
        };
        let plan = match plan_exact_save(doc, &prep.facts.video, &prep.track_ids()) {
            Ok(p) => p,
            Err(bl) => {
                self.blockers = bl.iter().map(exact_blocker_text).collect();
                return;
            }
        };
        let files: Vec<FileInput> = plan
            .files
            .iter()
            .map(|f| FileInput {
                index: f.index,
                duration_us: (f.duration.as_secs_f64() * 1_000_000.0).round().max(0.0) as u64,
            })
            .collect();
        let tracks: Vec<TrackInput> = plan
            .tracks
            .iter()
            .map(|t| TrackInput {
                id: t.id.clone(),
                sample_rate: source
                    .audio
                    .iter()
                    .find(|s| s.id == t.id)
                    .map_or(48_000, |s| s.sample_rate),
                gain: t.gain,
            })
            .collect();
        let ex = match export_core::plan::build(
            &request,
            &source,
            self.export.caps(),
            &files,
            &tracks,
            export_core::budget::OverheadModel::PROPOSAL,
        ) {
            Ok(p) => p,
            Err(e) => {
                self.blockers = vec![e.to_string()];
                return;
            }
        };
        let ext = if ex.request.container.extension().is_empty() {
            ext_fallback
        } else {
            ex.request.container.extension()
        };
        let names = output_names(self.base_name.trim(), ext, doc.mode(), plan.files.len());
        let lines: Vec<String> = ex
            .summary_rows(source.video.fps)
            .into_iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect();
        self.confirm = Some(Confirm {
            plan: ConfirmPlan::Export(Box::new((plan, ex))),
            text: PlanText {
                exact: true,
                title: "Eksport — dokładnie to zostanie zapisane".into(),
                lines,
            },
            names,
        });
    }

    fn start_save(&mut self, ctx: &egui::Context, c: Confirm, ffmpeg: Option<PathBuf>) {
        let Some(dir) = ffmpeg else {
            self.result = Some((false, vec!["Brak skonfigurowanego FFmpeg.".into()]));
            return;
        };
        let out_dir =
            if matches!(c.plan, ConfirmPlan::Export(_)) && !self.export_dir.trim().is_empty() {
                Some(PathBuf::from(self.export_dir.trim()))
            } else {
                self.clip.path.parent().map(Path::to_path_buf)
            };
        let Some(out_dir) = out_dir else {
            self.result = Some((false, vec!["Nie można ustalić folderu docelowego.".into()]));
            return;
        };
        let cancel = CancelToken::new();
        let progress = Arc::new(Mutex::new(Progress {
            file: 0,
            files: c.names.len(),
            phase: Phase::Writing,
            fraction: 0.0,
        }));
        let (tx, rx) = channel();
        let status = Arc::new(Mutex::new(String::new()));
        let status2 = Arc::clone(&status);
        let (opened, cancel2, prog2, ctx2) = (
            Arc::clone(&self.opened),
            cancel.clone(),
            Arc::clone(&progress),
            ctx.clone(),
        );
        let (settings, registry_dir) = (self.exact.clone(), self.registry_dir.clone());
        let spawned = std::thread::Builder::new()
            .name("mf-edit-save".into())
            .spawn(move || {
                let registry = registry_dir.as_deref().and_then(|d| Registry::open(d).ok());
                let owner = editor::jobs::current_owner();
                let reg = registry.as_ref().map(|r| (r, owner));
                let mut on_progress = |p: Progress| {
                    if let Ok(mut g) = prog2.lock() {
                        *g = p;
                    }
                    ctx2.request_repaint();
                };
                let done = match Ffmpeg::load(&FfmpegOptions {
                    dir: dir.clone(),
                    hw: HwMode::Software,
                }) {
                    Ok(ff) => match &c.plan {
                        ConfirmPlan::Fast(plan) => {
                            // the source file is written by the media helper process (FFI-ISO-01); no silent fall-back to the in-process writer
                            match helper_next_to_exe()
                                .ok_or_else(|| {
                                    "Nie znaleziono mf-mediahelper.exe obok programu.".to_string()
                                })
                                .and_then(|h| {
                                    std::fs::canonicalize(&dir)
                                        .map(|d| Isolation::new(h, d))
                                        .map_err(|e| format!("folder FFmpeg: {e}"))
                                }) {
                                Ok(iso) => Done::Fast(fast_save_isolated(
                                    &ff,
                                    &iso,
                                    &opened,
                                    plan,
                                    &out_dir,
                                    &c.names,
                                    &cancel2,
                                    reg,
                                    &mut on_progress,
                                )),
                                Err(e) => Done::Fast(SaveReport {
                                    outcome: SaveOutcome {
                                        published: vec![],
                                        error: Some(SaveError::Io(e)),
                                    },
                                    files: vec![],
                                    metadata: None,
                                }),
                            }
                        }
                        ConfirmPlan::Export(b) => {
                            let (plan, ex) = &**b;
                            Done::Export(HelperTools::verify(&dir).and_then(|tools| {
                                export_save(
                                    &ff,
                                    &tools,
                                    &opened,
                                    plan,
                                    ex,
                                    &out_dir,
                                    &c.names,
                                    None,
                                    &cancel2,
                                    reg,
                                    &mut |s| {
                                        let text = match s {
                                            ExportStatus::Encoding {
                                                file,
                                                attempt,
                                                of,
                                                video_kbps,
                                            } => format!(
                                                "Plik {}: kodowanie, próba {attempt} z {of}{}",
                                                file + 1,
                                                video_kbps.map_or(String::new(), |k| format!(
                                                    ", bitrate obrazu {k} kbit/s"
                                                ))
                                            ),
                                            ExportStatus::Measured {
                                                file,
                                                attempt,
                                                bytes,
                                                limit,
                                            } => format!(
                                                "Plik {}: próba {attempt} — zmierzono {} bajtów{}",
                                                file + 1,
                                                bytes,
                                                limit.map_or(String::new(), |l| format!(
                                                    " (limit {l})"
                                                ))
                                            ),
                                            ExportStatus::Validating { file } => {
                                                format!(
                                                    "Plik {}: sprawdzanie zapisanego pliku",
                                                    file + 1
                                                )
                                            }
                                        };
                                        if let Ok(mut g) = status2.lock() {
                                            *g = text;
                                        }
                                        ctx2.request_repaint();
                                    },
                                    &mut on_progress,
                                )
                            }))
                        }
                        ConfirmPlan::Exact(plan) => {
                            Done::Exact(HelperTools::verify(&dir).and_then(|tools| {
                                exact_save(
                                    &ff,
                                    &tools,
                                    &opened,
                                    plan,
                                    &out_dir,
                                    &c.names,
                                    &settings,
                                    &cancel2,
                                    reg,
                                    &mut on_progress,
                                )
                            }))
                        }
                    },
                    Err(e) => Done::Fast(SaveReport {
                        outcome: SaveOutcome {
                            published: vec![],
                            error: Some(SaveError::Io(e)),
                        },
                        files: vec![],
                        metadata: None,
                    }),
                };
                let _ = tx.send(Box::new(done));
                ctx2.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.save = Some(SaveRun {
                    rx,
                    progress,
                    status,
                    cancel,
                    started: Instant::now(),
                })
            }
            Err(e) => self.result = Some((false, vec![format!("Nie można uruchomić zapisu: {e}")])),
        }
    }

    /// Collects the result of a finished save; returns the folder to rescan when files were published.
    fn poll_save(&mut self) -> Option<PathBuf> {
        let run = self.save.as_ref()?;
        let rep = match run.rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                self.save = None;
                self.result = Some((
                    false,
                    vec!["Zapis zakończył się nieoczekiwanie; nic nie opublikowano.".into()],
                ));
                return None;
            }
        };
        let secs = run.started.elapsed().as_secs_f32();
        self.save = None;
        let mut lines = Vec::new();
        let rep = match *rep {
            Done::Fast(r) => r,
            Done::Exact(Err(e)) => {
                self.result = Some((false, vec![format!("Zapis dokładny nie powiódł się: {e}")]));
                return None;
            }
            Done::Export(Err(e)) => {
                self.result = Some((false, vec![format!("Eksport nie powiódł się: {e}")]));
                return None;
            }
            Done::Export(Ok(r)) => {
                let ok = r.outcome.error.is_none();
                match &r.outcome.error {
                    Some(e) => lines.push(match &r.gave_up {
                        Some((_, g)) => format!("Nic nie opublikowano: {}", g.explain()),
                        None => save_error_text(e),
                    }),
                    None => lines.push(format!(
                        "Wyeksportowano {} plik(ów) w {secs:.1} s. Oryginał nie został zmieniony.",
                        r.files.len()
                    )),
                }
                for t in &r.attempts {
                    lines.push(format!(
                        "• plik {}, próba {}: {} bajtów (obraz {}, dźwięk {}, kontener {}){}",
                        t.file + 1,
                        t.attempt,
                        t.bytes,
                        t.video_payload,
                        t.audio_payload,
                        t.container_overhead,
                        t.video_kbps
                            .map_or(String::new(), |k| format!(", bitrate obrazu {k} kbit/s"))
                    ));
                }
                for (path, c) in &r.files {
                    lines.push(format!(
                        "• {} — {} bajtów ({:.2} MiB), {}×{}, {} klatek; po zapisie zmierzono rozmiar i sprawdzono strumienie, czasy, dźwięk i dekodowanie",
                        path.display(),
                        c.bytes,
                        c.bytes as f64 / 1_048_576.0,
                        c.size.0,
                        c.size.1,
                        c.video_frames
                    ));
                }
                self.result = Some((ok, lines));
                let dir = self.export_dir.trim();
                return (!r.outcome.published.is_empty())
                    .then(|| {
                        if dir.is_empty() {
                            self.clip.path.parent().map(Path::to_path_buf)
                        } else {
                            Some(PathBuf::from(dir))
                        }
                    })
                    .flatten();
            }
            Done::Exact(Ok(r)) => {
                let ok = r.outcome.error.is_none();
                match &r.outcome.error {
                    Some(e) => lines.push(save_error_text(e)),
                    None => lines.push(format!(
                        "Zapisano {} plik(ów) w {secs:.1} s. Oryginał nie został zmieniony.",
                        r.files.len()
                    )),
                }
                for f in &r.files {
                    lines.push(format!(
                        "• {} — {} MiB, {} klatek, obraz {}, koder {} {:.1} s; po zapisie sprawdzono: strumienie i kodeki, czasy wszystkich klatek, długość dźwięku, dekodowanie bez błędów",
                        f.path.display(),
                        f.check.bytes / (1 << 20),
                        f.check.video_frames,
                        format_time(f.check.video_duration),
                        f.run.encoder,
                        f.run.seconds
                    ));
                }
                self.result = Some((ok, lines));
                return (!r.outcome.published.is_empty())
                    .then(|| self.clip.path.parent().map(Path::to_path_buf))
                    .flatten();
            }
        };
        let ok = rep.outcome.error.is_none();
        match &rep.outcome.error {
            Some(e) => lines.push(save_error_text(e)),
            None => lines.push(format!(
                "Zapisano {} plik(ów) w {secs:.1} s. Oryginał nie został zmieniony.",
                rep.files.len()
            )),
        }
        for f in &rep.files {
            lines.push(format!(
                "• {} — {} MiB, obraz {} ({} pakietów wideo), zweryfikowano po zapisie",
                f.path.display(),
                f.verify.bytes / (1 << 20),
                format_time(f.verify.video_duration),
                f.verify.packets.first().copied().unwrap_or(0)
            ));
        }
        if let Some(m) = &rep.metadata {
            let moved: Vec<String> = m
                .transferred
                .iter()
                .flat_map(|r| r.transferred.iter().cloned())
                .collect();
            let omitted: Vec<String> = m
                .transferred
                .iter()
                .flat_map(|r| r.omitted.iter().cloned())
                .collect();
            lines.push(format!(
                "Metadane — przeniesione: {}; pominięte: {}; ustawione przez muxer: {}.",
                join_or_none(&moved),
                join_or_none(&omitted),
                m.recomputed.join(", ")
            ));
        }
        self.result = Some((ok, lines));
        (!rep.outcome.published.is_empty())
            .then(|| self.clip.path.parent().map(Path::to_path_buf))
            .flatten()
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.confirm else { return };
        let (title, lines, names, exact) = (
            c.text.title.clone(),
            c.text.lines.clone(),
            c.names.clone(),
            c.text.exact,
        );
        let mut action = 0; // 1 = save, 2 = cancel
        egui::Window::new("Co zostanie zapisane")
            .collapsible(false)
            .resizable(true)
            .default_width(640.0)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.colored_label(
                    if exact {
                        Color32::from_rgb(120, 200, 120)
                    } else {
                        WARN
                    },
                    title,
                );
                egui::ScrollArea::vertical()
                    .max_height(260.0)
                    .show(ui, |ui| {
                        for l in &lines {
                            ui.label(l);
                        }
                    });
                ui.separator();
                ui.label("Pliki (nic nie zostanie nadpisane):");
                for n in &names {
                    ui.monospace(n);
                }
                ui.horizontal(|ui| {
                    let label = if exact {
                        "Zapisz"
                    } else {
                        "Zapisz mimo różnic"
                    };
                    if ui.button(label).clicked() {
                        action = 1;
                    }
                    if ui.button("Anuluj").clicked() {
                        action = 2;
                    }
                });
            });
        match action {
            1 => {
                if let Some(c) = self.confirm.take() {
                    let dir = self.ffmpeg.clone();
                    self.start_save(ctx, c, dir);
                }
            }
            2 => self.confirm = None,
            _ => {}
        }
    }
}

fn join_or_none(v: &[String]) -> String {
    if v.is_empty() {
        "—".into()
    } else {
        v.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_time_entry_parses_every_documented_form_without_rounding() {
        assert_eq!(parse_time("90").unwrap(), Time::from_secs(90));
        assert_eq!(parse_time("1:30").unwrap(), Time::from_secs(90));
        assert_eq!(
            parse_time("1:02:03.5").unwrap(),
            Time::new(37_235, 10).unwrap()
        );
        assert_eq!(parse_time("0:00:01,250").unwrap(), Time::from_millis(1250));
        // a fraction finer than a millisecond is kept exactly (one frame at 30 fps is not a whole number of milliseconds)
        assert_eq!(
            parse_time("0.033333333").unwrap(),
            Time::new(33_333_333, 1_000_000_000).unwrap()
        );
        for bad in [
            "",
            "abc",
            "1:2:3:4",
            "1.2.3",
            "-5",
            "1:-2",
            "0.1234567891",
            "::",
        ] {
            assert!(parse_time(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn time_text_is_h_mm_ss_mmm_and_round_trips_whole_milliseconds() {
        assert_eq!(format_time(Time::from_millis(0)), "0:00:00.000");
        assert_eq!(format_time(Time::from_millis(3_723_456)), "1:02:03.456");
        for ms in [0, 1, 999, 1000, 59_999, 3_600_000, 86_399_999] {
            assert_eq!(
                parse_time(&format_time(Time::from_millis(ms))).unwrap(),
                Time::from_millis(ms)
            );
        }
    }

    #[test]
    fn output_names_are_distinct_and_numbered() {
        assert_eq!(output_names("a", "mp4", SaveMode::Joined, 3), vec!["a.mp4"]);
        assert_eq!(
            output_names("a", "mkv", SaveMode::Separate, 2),
            vec!["a (1 z 2).mkv", "a (2 z 2).mkv"]
        );
    }
}

// ---- hooks of the scripted self-test (`--editor-selftest`) ------------------------------------------------------------------------------------
//
// They drive the SAME session methods the interactive controls use (add range, gesture drag, undo/redo, plan → save), so the scripted run exercises
// the real window's editor, player thread and save worker. Nothing here is compiled out: they are plain methods, used only when the flag is given.

/// Counters of the document for the self-test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocSummary {
    /// Number of ranges.
    pub ranges: usize,
    /// Total duration of the joined result (whole milliseconds, rounded).
    pub total_ms: i64,
    /// Undo is possible.
    pub can_undo: bool,
}

impl EditorUi {
    /// True once the scan finished and the session exists.
    #[must_use]
    pub fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Open(_))
    }

    fn session(&mut self) -> Result<&mut Session, String> {
        match &mut self.stage {
            Stage::Open(s) => Ok(s),
            _ => Err("the editor is not open".into()),
        }
    }

    /// Document counters.
    #[must_use]
    pub fn script_summary(&self) -> Option<DocSummary> {
        match &self.stage {
            Stage::Open(s) => Some(DocSummary {
                ranges: s.ed.doc().len(),
                total_ms: (hns(s.ed.doc().total_duration()) + 5_000) / 10_000,
                can_undo: s.ed.can_undo(),
            }),
            _ => None,
        }
    }

    /// Adds a range (as the "add range" control does).
    pub fn script_add(&mut self, from: Time, to: Time) -> Result<(), String> {
        let s = self.session()?;
        s.apply(|d| d.add(from, to).map(|_| ()))
            .ok_or_else(|| s.msg.clone().unwrap_or_default())
    }

    /// Moves the start of range number `index` (0-based) in `steps` small steps inside ONE drag gesture (one undo step), like a drag with the mouse.
    pub fn script_drag_start(&mut self, index: usize, to: Time, steps: u32) -> Result<(), String> {
        let s = self.session()?;
        let e = *s.ed.doc().ranges().get(index).ok_or("no such range")?;
        let (a, b) = (hns(e.range.start()), hns(to));
        s.ed.begin_gesture();
        for k in 1..=steps.max(1) {
            let t = s.snap(Time::from_hns(
                a + (b - a) * i64::from(k) / i64::from(steps.max(1)),
            ));
            if let Err(e2) = s.ed.apply(|d| d.set_start(e.id, t)) {
                s.ed.end_gesture(false);
                return Err(e2.to_string());
            }
        }
        s.ed.end_gesture(true);
        Ok(())
    }

    /// Undo / redo.
    pub fn script_undo(&mut self, redo: bool) -> bool {
        self.session()
            .map(|s| if redo { s.ed.redo() } else { s.ed.undo() })
            .unwrap_or(false)
    }

    /// Moves the playhead like a click on the timeline.
    pub fn script_seek(&mut self, t: Time, send: &mut dyn FnMut(VCmd)) {
        if let Ok(s) = self.session() {
            s.seek(t, send);
        }
    }

    /// Plans the save in `mode`/`policy` and starts it exactly as the confirmation dialog's "Zapisz" does, but only when the plan is exact.
    /// Returns the plan's headline.
    pub fn script_save(
        &mut self,
        ctx: &egui::Context,
        mode: SaveMode,
        policy: SnapPolicy,
    ) -> Result<String, String> {
        let s = self.session()?;
        s.apply(|d| {
            d.set_mode(mode);
            Ok(())
        });
        s.policy = policy;
        s.prepare_save();
        if !s.blockers.is_empty() {
            return Err(s.blockers.join(" | "));
        }
        let c = s.confirm.take().ok_or("no plan")?;
        if !c.text.exact {
            return Err(format!("the plan is not exact: {}", c.text.title));
        }
        let title = c.text.title.clone();
        let dir = s.ffmpeg.clone();
        s.start_save(ctx, c, dir);
        Ok(title)
    }

    /// Plans an EXACT (re-encoding) save of the joined or separate selection with the default settings and starts it as the dialog's "Zapisz" does.
    /// Returns the plan's headline.
    pub fn script_save_exact(
        &mut self,
        ctx: &egui::Context,
        mode: SaveMode,
    ) -> Result<String, String> {
        let s = self.session()?;
        s.apply(|d| {
            d.set_mode(mode);
            Ok(())
        });
        s.kind = SaveKind::Exact;
        // a name of its own: the fast saves of the script already used the default one and nothing is ever overwritten
        s.base_name = s.base_name.replace("(cięcie)", "(dokładny)");
        s.prepare_save();
        s.kind = SaveKind::Fast;
        if !s.blockers.is_empty() {
            return Err(s.blockers.join(" | "));
        }
        let c = s.confirm.take().ok_or("no plan")?;
        let title = c.text.title.clone();
        let dir = s.ffmpeg.clone();
        s.start_save(ctx, c, dir);
        Ok(title)
    }

    /// Result of the last save (`(ok, lines)`), once it finished.
    #[must_use]
    pub fn script_result(&self) -> Option<(bool, Vec<String>)> {
        match &self.stage {
            Stage::Open(s) if s.save.is_none() => s.result.clone(),
            _ => None,
        }
    }

    /// A save is running.
    #[must_use]
    pub fn script_saving(&self) -> bool {
        self.saving()
    }

    /// Forgets the last result (before the next save of the script).
    pub fn script_clear_result(&mut self) {
        if let Ok(s) = self.session() {
            s.result = None;
        }
    }
}
