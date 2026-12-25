//! Editor mode of the library window (Phase 04-A): several ranges of one recording on a timeline, preview of the joined selection, independent
//! audio settings, and "Wytnij i zapisz" (stream-copy save with the real boundaries shown before anything is written).
//!
//! The window never edits the file it shows. The model (`edit_core`) is exact rational time and a non-destructive document; everything that can take
//! time runs on a worker thread: the container scan when the editor opens, and the save (progress from a one-slot mailbox, cancellable). The UI thread
//! only draws and handles input. Playback of the selection is steered by the player thread (`video::SetPlan`), which skips the rejected parts
//! without playing them.
//!
//! Texts shown to the user are Polish (the window's language); the code and comments are English.

use std::collections::HashMap;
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
    PlanText, blocker_text_in, edit_error_text_in, exact_blocker_text_in, exact_plan_text_in,
    plan_text_in, save_error_text_in,
};
use editor::exact::{
    ExactEncoder, ExactReport, ExactSettings, HelperTools, exact_save, planned_format,
};
use editor::export::{ExportReport, ExportStatus, export_save};
use editor::isolated::{Isolation, helper_next_to_exe};
use editor::save::{Opened, SaveReport, fast_save_isolated, open_for_edit_isolated};
use editor::timeline_thumbs::{
    CACHE_BUDGET_BYTES, TILE_H, TILE_W, TileCache, TileKey, TimelineThumbs, step_ms_for,
    visible_indices,
};
use editor::timeline_wave::{Column, TimelineWaves};
use export_core::lang::MsgLang;
use export_core::plan::{ExportPlan, FileInput, TrackInput};
use export_core::queue::{CancelOutcome, ExportQueue, JobStatus};
use player_ffmpeg::{Ffmpeg, FfmpegOptions, HwMode};

/// The media helper the editor starts: the one next to the running program. Only in unit tests of this crate may `MF_TEST_MEDIAHELPER` name a project-built copy
/// (the controlled integration run of Task 056C, whose folder carries the artifact manifest); the program itself never reads that variable.
fn helper_path() -> Option<std::path::PathBuf> {
    if cfg!(test)
        && let Some(p) = std::env::var_os("MF_TEST_MEDIAHELPER")
    {
        let p = std::path::PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    helper_next_to_exe()
}

use crate::autosave::Autosave;
use crate::edit_project::{HeldChoice, Recovery, SessionProject};
use crate::video::{Cmd as VCmd, Info};
use edit_core::project::ViewState;

const GREY: Color32 = crate::theme::TEXT_DIM;
const WARN: Color32 = crate::theme::WARNING;
const RANGE_FILL: Color32 = crate::theme::RANGE_FILL;
const RANGE_SEL: Color32 = crate::theme::RANGE_SELECTED;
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
        return Err(tr_ed("ed.fraction-of-a-second"));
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

/// Shortest visible span of the timeline (never longer than the whole clip).
const MIN_SPAN_SECS: f64 = 0.5;

/// Keeps a visible window `(start, span)` inside the clip `[lo, lo + full]`; works for a non-zero origin and for a clip shorter than the
/// minimum span.
#[must_use]
fn clamp_view(view: (f64, f64), lo: f64, full: f64) -> (f64, f64) {
    let full = full.max(0.001);
    let span = if view.1.is_finite() {
        view.1.clamp(MIN_SPAN_SECS.min(full), full)
    } else {
        full
    };
    let start = if view.0.is_finite() { view.0 } else { lo };
    (start.clamp(lo, (lo + full - span).max(lo)), span)
}

/// Zooms by `factor` (< 1 zooms in) keeping the time `anchor` at the same place on screen.
#[must_use]
fn zoom_view(view: (f64, f64), lo: f64, full: f64, factor: f64, anchor: f64) -> (f64, f64) {
    let old = view.1.max(1e-6);
    let span = (old * factor).clamp(MIN_SPAN_SECS.min(full.max(0.001)), full.max(0.001));
    clamp_view((anchor - (anchor - view.0) * (span / old), span), lo, full)
}

/// Moves the window by `delta` seconds (the end of the clip stops it).
#[must_use]
fn pan_view(view: (f64, f64), lo: f64, full: f64, delta: f64) -> (f64, f64) {
    clamp_view((view.0 + delta, view.1), lo, full)
}

/// Shortest range a drag on the empty timeline may create (shorter drags are treated as a click).
fn min_new_range() -> Time {
    Time::from_hns(500_000) // 50 ms
}

/// The range a drag from `anchor` to `cur` creates inside the free gap `[gap_lo, gap_hi]`: ordered, clamped to the gap (it can never overlap a
/// neighbour) and `None` when it is shorter than [`min_new_range`].
#[must_use]
fn new_range_bounds(anchor: Time, cur: Time, gap_lo: Time, gap_hi: Time) -> Option<(Time, Time)> {
    let clamp = |t: Time| t.max(gap_lo).min(gap_hi);
    let (a, b) = (clamp(anchor), clamp(cur));
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let len = hi.checked_sub(lo)?;
    (len >= min_new_range()).then_some((lo, hi))
}

/// The position of the LAST primary-button press in this frame's input events.
#[must_use]
fn last_primary_press(events: &[egui::Event]) -> Option<Pos2> {
    events.iter().rev().find_map(|e| match e {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            ..
        } => Some(*pos),
        _ => None,
    })
}

/// Where a drag on the timeline BEGAN (L-136, Task 018 S6). egui reports `interact_pointer_pos()` in the frame in which the drag is *recognised*, after the
/// pointer has already travelled past the click-distance threshold: on a 5-minute clip shown across 800 px that is 2-3 s late, so a selection started there
/// would not begin where the user pressed the button. The origin is therefore the remembered press position; the fallbacks keep the old behaviour when no
/// press event was seen (e.g. a drag that started outside the window).
#[must_use]
fn drag_origin(
    press: Option<Pos2>,
    press_origin: Option<Pos2>,
    interact: Option<Pos2>,
) -> Option<Pos2> {
    press.or(press_origin).or(interact)
}

/// Whether track `i` is silent in the PREVIEW: muted itself, or another track is soloed. Solo is a preview aid only (never saved, never part of the
/// result); the result is decided by "include in the file".
/// Room left of the time axis for the names of the audio tracks.
const LANE_NAMES_W: f32 = 68.0;

/// Overall volume and mute in the listening tab (the same setting as under the picture of the player). Returns (changed, the two
/// responses). Two short lines: the tool column of a small window is narrow.
fn master_controls(
    ui: &mut egui::Ui,
    master: &mut (f32, bool),
) -> (bool, egui::Response, egui::Response) {
    let level = ui
        .horizontal(|ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - 160.0).clamp(48.0, 120.0);
            ui.add(
                egui::Slider::new(&mut master.0, 0.0..=2.0)
                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                    .text(tr_ed("pl.volume")),
            )
        })
        .inner;
    let mute = ui
        .checkbox(&mut master.1, tr_ed("pl.mute"))
        .on_hover_text(tr_ed("pl.mute.hint"));
    ui.separator();
    (level.changed() || mute.changed(), level, mute)
}

/// What the confirmation window shows.
struct ConfirmView<'a> {
    title: &'a str,
    exact: bool,
    lines: &'a [String],
    effects: &'a [String],
    reencode: bool,
    names: &'a [String],
    save_label: &'a str,
    offer_queue: bool,
}

/// The window "what will be saved". Returns (0 = nothing, 1 = save, 2 = cancel, 3 = queue; the place of the Cancel button). In a low
/// window all the text scrolls, so the buttons stay on the screen (at 1000 x 640 and 150 % they were below it).
fn confirm_window(ctx: &egui::Context, v: &ConfirmView<'_>) -> (u8, Rect) {
    let mut out = (0_u8, Rect::NOTHING);
    let area = crate::start_ui::below_nav(ctx);
    let low = area.height() < 600.0;
    egui::Window::new(tr_ed("ed.what-will-be-saved"))
        .collapsible(false)
        .resizable(true)
        .default_width(640.0)
        .constrain_to(area)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            ui.colored_label(if v.exact { crate::theme::SUCCESS } else { WARN }, v.title);
            let body = |ui: &mut egui::Ui| {
                for line in v.effects {
                    ui.label(line);
                }
                if v.reencode {
                    ui.colored_label(WARN, reencode_note());
                }
                ui.separator();
                ui.label(tr_ed("ed.files-nothing-will-be"));
                for n in v.names {
                    ui.monospace(n);
                }
            };
            let lines = |ui: &mut egui::Ui| {
                for l in v.lines {
                    ui.label(l);
                }
            };
            if low {
                egui::ScrollArea::vertical()
                    .id_salt("confirm-all")
                    .max_height((area.height() - 130.0).max(80.0))
                    .show(ui, |ui| {
                        lines(ui);
                        body(ui);
                    });
            } else {
                egui::ScrollArea::vertical()
                    .max_height(260.0)
                    .show(ui, lines);
                body(ui);
            }
            ui.horizontal(|ui| {
                if ui.button(v.save_label).clicked() {
                    out.0 = 1;
                }
                if v.offer_queue
                    && ui
                        .button(tr_ed("ed.add-to-queue"))
                        .on_hover_text(tr_ed("ed.the-job-runs-after"))
                        .clicked()
                {
                    out.0 = 3;
                }
                let cancel = ui.button(tr_ed("ed.cancel"));
                if cancel.clicked() {
                    out.0 = 2;
                }
                out.1 = cancel.rect;
            });
        });
    out
}

/// The listening controls of one track card: mute, solo and the preview level. NARROW is a tool column in a small window: there the
/// level takes its own line. One line was wider than the column, which pushed the panel edge and laid the picture over the column.
fn listen_controls(
    ui: &mut egui::Ui,
    muted: &mut bool,
    solo: &mut bool,
    gain: &mut f32,
) -> (egui::Response, egui::Response, egui::Response) {
    let level = |ui: &mut egui::Ui, gain: &mut f32| {
        ui.add(
            egui::Slider::new(gain, 0.0..=2.0)
                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
        )
        .on_hover_text(tr_ed("ed.preview-volume-of-this"))
    };
    let label = |ui: &mut egui::Ui| ui.colored_label(GREY, tr_ed("ed.preview-2"));
    let switches = |ui: &mut egui::Ui, muted: &mut bool, solo: &mut bool| {
        let m = ui.checkbox(muted, tr_ed("ed.mute"));
        let s = ui
            .checkbox(solo, "solo")
            .on_hover_text(tr_ed("ed.plays-only-this-track"));
        (m, s)
    };
    if ui.available_width() < 300.0 {
        let (m, s) = ui
            .horizontal_wrapped(|ui| {
                label(ui);
                switches(ui, muted, solo)
            })
            .inner;
        let g = ui.horizontal(|ui| level(ui, gain)).inner;
        (m, s, g)
    } else {
        ui.horizontal_wrapped(|ui| {
            label(ui);
            // as wide as the column allows: a fixed wide slider pushed the panel out of its place
            ui.spacing_mut().slider_width = (ui.available_width() - 250.0).clamp(48.0, 120.0);
            let (m, s) = switches(ui, muted, solo);
            (m, s, level(ui, gain))
        })
        .inner
    }
}

#[must_use]
fn preview_silent(muted: bool, solo: Option<usize>, i: usize) -> bool {
    muted || solo.is_some_and(|s| s != i)
}

/// The window that fits the whole clip.
#[must_use]
fn fit_view(lo: f64, full: f64) -> (f64, f64) {
    (lo, full.max(0.001))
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

/// A text of the editor in the interface language (`ed.*` keys, ADR 0069).
/// The language of the engine's messages: the interface language of this thread (the engine takes it as a parameter and keeps no state of its own).
pub(crate) fn msg_lang() -> MsgLang {
    if localization::current() == localization::Lang::PL {
        MsgLang::Pl
    } else {
        MsgLang::En
    }
}

pub(crate) fn tr_ed(key: &'static str) -> String {
    localization::Msg::new(key).render()
}

/// The same with values: they take the places `{a}`, `{b}`, ... of the message, in order. Values are shown as they are.
pub(crate) fn trf_ed(key: &'static str, values: &[&dyn std::fmt::Display]) -> String {
    const NAMES: [&str; 10] = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
    values
        .iter()
        .zip(NAMES)
        .fold(localization::Msg::new(key), |m, (v, name)| {
            m.text(name, v.to_string())
        })
        .render()
}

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
    /// The person asked to open a verified result file in the player.
    pub open_result: Option<(PathBuf, Option<String>)>,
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
    /// The edit document this plan was made from: when the save succeeds, this is the state that is "saved" (L-111).
    doc: Document,
}

/// Replaces the container ids of the tracks in a text of the editor or export crates by the position the person sees ("ścieżka N" / "track N").
fn name_tracks_by_position(ids: &[&str], text: &str, lang: MsgLang) -> String {
    let (lower, upper) = match lang {
        MsgLang::Pl => ("ścieżka", "Ścieżka"),
        MsgLang::En => ("track", "Track"),
    };
    let mut s = text.to_string();
    for (i, id) in ids.iter().enumerate() {
        for sep in [":", " "] {
            for noun in [lower, upper] {
                s = s.replace(
                    &format!("{noun} {id}{sep}"),
                    &format!("{noun} {}{sep}", i + 1),
                );
            }
        }
    }
    // the export plan lists the streams by the bare id ("track:2 160 kbit/s"); the replacement never contains an id, so no second pass hits it
    for (i, id) in ids.iter().enumerate() {
        s = s.replace(&format!("{id} "), &format!("{lower} {} ", i + 1));
    }
    s
}

/// What the save will do to the level of every track, one line per track, from the document the plan is made of. Only "zapisz głośność na stałe"
/// with a level other than 100 % changes the level in the file; the volume of the listening tab, mute and solo never do on their own.
fn track_effects(
    tracks: &[edit_core::edl::TrackSetting],
    audio: export_core::request::AudioMode,
) -> Vec<String> {
    use export_core::request::AudioMode;
    if audio == AudioMode::None {
        return vec![tr_ed("ed.file-without-sound-no")];
    }
    let mix = if audio == AudioMode::Mix {
        format!("{} ", tr_ed("ed.in-one-mix"))
    } else {
        String::new()
    };
    tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let n = i + 1;
            if !t.include_in_output {
                trf_ed("ed.track-not-written-to", &[&n])
            } else if bakes_a_level(t) {
                trf_ed(
                    "ed.track-permanent",
                    &[&n, &mix, &format!("{:.0}", t.preview_gain * 100.0)],
                )
            } else {
                trf_ed("ed.track-unchanged", &[&n, &mix])
            }
        })
        .collect()
}

/// The track's level is written into the file (which needs its sound encoded again).
fn bakes_a_level(t: &edit_core::edl::TrackSetting) -> bool {
    t.include_in_output && t.bake_gain && (t.preview_gain - 1.0).abs() > f32::EPSILON
}

/// The note shown next to the track lines when a level is written into the file.
fn reencode_note() -> String {
    tr_ed("ed.a-permanent-volume-needs")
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

/// One export waiting in the queue (Task 016): what was confirmed, not files (nothing is written for a job that has not started).
struct QueuedExport {
    /// The document the (immutable) plan was made from.
    doc: Document,
    plan: Box<(ExactSavePlan, ExportPlan)>,
    names: Vec<String>,
    out_dir: PathBuf,
    /// The source as it was when the job was queued; checked again right before it starts.
    source: PathBuf,
    source_len: u64,
}

struct SaveRun {
    rx: Receiver<Box<Done>>,
    progress: Arc<Mutex<Progress>>,
    /// What an export is doing now (attempt, measured size); empty for the other kinds.
    status: Arc<Mutex<String>>,
    cancel: CancelToken,
    started: Instant,
}

/// The tabs of the tool column of the editor (057).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EdTab {
    Ranges,
    Listen,
    ToFile,
}

/// Which half of the per-track settings a tab shows: what is heard in the preview (changes nothing in the file) or what goes into the file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TrackPart {
    Listen,
    File,
}

struct Session {
    /// Overall volume and mute, as the window had them this frame.
    master: (f32, bool),
    /// A lower timeline with narrower sound lanes, for short windows; the view, the position and the thumbnails stay as they are.
    timeline_compact: bool,
    clip: ClipRef,
    tab: EdTab,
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
    /// Exports waiting for their turn (bounded, one encode at a time; in memory only).
    queue: ExportQueue<QueuedExport>,
    /// The queue job the running save belongs to.
    queue_active: Option<u64>,
    /// Set when the window is closing: no queued job may start any more.
    queue_closed: AtomicBool,
    /// Context of the window (taken from the last drawn frame) for starting a queued job.
    ctx_hint: Option<egui::Context>,
    /// Folder of the export files as typed (empty = the folder of the source file).
    export_dir: String,
    /// Folder of the registry of unfinished saves (recovery after a crash).
    registry_dir: Option<PathBuf>,
    preview_selection: bool,
    plan_sent: Vec<(i64, i64)>,
    tracks_sent: Vec<(f32, bool)>,
    drag: Option<(RangeId, Grab)>,
    /// A range being drawn by dragging on an empty part of the timeline: (anchor, current, free gap start, free gap end). Nothing is added until the
    /// button is released (one undo step).
    new_drag: Option<(Time, Time, Time, Time)>,
    /// Where the primary button last went DOWN on the screen (L-136): egui reports the pointer only after the drag threshold was passed.
    press_pos: Option<Pos2>,
    /// Track played alone in the preview (index); not part of the document.
    solo: Option<usize>,
    base_name: String,
    confirm: Option<Confirm>,
    blockers: Vec<String>,
    save: Option<SaveRun>,
    /// The document the running save was made from (becomes `baseline` when the save succeeds).
    save_doc: Option<Document>,
    /// The document as it was when the session started or when it was last saved/exported successfully: a document that differs from it is an
    /// unsaved edit (L-111). Nothing is stored on disk.
    baseline: Document,
    /// Files of the last finished save that were published AND verified (the names a person can open; never a predicted name).
    published: Vec<PathBuf>,
    /// Video codec of the files of the running/last save (`h264`, `hevc`, ...), for choosing the player backend when a result is opened.
    save_codec: Option<String>,
    /// A result file the person asked to open (taken by the window).
    open_result: Option<(PathBuf, Option<String>)>,
    result: Option<(bool, Vec<String>)>,
    msg: Option<String>,
    cursor: Option<(Time, Instant)>,
    last_scrub: Instant,
    /// The newest position of the pointer during a drag that sends FAST preview seeks (Task 020, L-142); the exact seek at the end of the drag goes there.
    scrub_last: Option<Time>,
    /// Visible window of the timeline: (start seconds, span seconds).
    view: (f64, f64),
    /// Timeline thumbnails of this clip (Task 017-T, ADR 0049): one helper at a time, bounded caches; `None` without a configured FFmpeg folder.
    thumbs: Option<TimelineThumbs>,
    /// Tiles in memory (RGB, byte-bounded LRU).
    thumb_cache: TileCache,
    /// Textures of the tiles on screen (at most `MAX_THUMB_TEXTURES`): (texture, frame of the last use).
    thumb_tex: HashMap<TileKey, (egui::TextureHandle, u64)>,
    thumb_frame: u64,
    /// Autosave and the stored edit of this source (Task 017-U).
    project: SessionProject,
    /// Per-track waveforms of this clip (Task 017-T part C, ADR 0049); `None` without FFmpeg or without audio tracks.
    waves: Option<TimelineWaves>,
    /// Columns of the lanes as last computed, with what they were computed for: (analysis version, window start, window span, width in pixels).
    wave_cols: (Vec<Vec<Column>>, (u64, u64, u64, usize)),
}

/// Most thumbnail textures kept (about 2 MiB of video memory at 96x54).
const MAX_THUMB_TEXTURES: usize = 96;
/// Height of the timeline, full and low, and of one sound lane under it (points).
const TIMELINE_H: f32 = 78.0;
const TIMELINE_H_LOW: f32 = 44.0;
const LANE_H: f32 = 22.0;
const LANE_H_LOW: f32 = 11.0;

impl Drop for Session {
    fn drop(&mut self) {
        // stopping the thumbnail helper may take a moment: never on the window thread
        let (thumbs, waves) = (self.thumbs.take(), self.waves.take());
        if thumbs.is_some() || waves.is_some() {
            let _ = std::thread::Builder::new()
                .name("timeline-assets-close".into())
                .spawn(move || drop((thumbs, waves)));
        }
    }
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
    /// Overall volume and mute of the player (the window owns them; set before `show`). A change goes back as `VCmd::SetMaster`.
    pub master: (f32, bool),
    /// Writer of unfinished edits (Task 017-U); `None` without a library database.
    autosave: Option<Arc<Autosave>>,
    db_path: Option<PathBuf>,
    /// Stored edits of earlier runs.
    pub recovery: Recovery,
}

impl EditorUi {
    /// Test seam for the export step without FFmpeg processes: 640 x 360, 30 frames a second, the tracks of the open clip, a named NVENC build.
    #[cfg(test)]
    pub(crate) fn simulate_export_probe_for_test(&mut self) {
        let Stage::Open(s) = &mut self.stage else {
            panic!("no open editor");
        };
        let audio = s
            .opened
            .prepared
            .track_ids()
            .into_iter()
            .map(|id| export_core::caps::SourceAudio {
                id,
                sample_rate: 48_000,
                channels: 2,
            })
            .collect();
        let source = export_core::caps::Source {
            video: export_core::caps::SourceVideo {
                codec: "h264".into(),
                width: 640,
                height: 360,
                bit_depth: 8,
                hdr: false,
                chroma_420: true,
                fps: (30, 1),
                variable_rate: false,
                peak_fps_milli: None,
            },
            audio,
        };
        let names = || vec!["h264_nvenc".to_string(), "hevc_nvenc".to_string()];
        let env = export_core::caps::Environment {
            ffmpeg_version: "n8.1.3-simulated".into(),
            encoders_present: names(),
            encoders_working: names(),
        };
        s.export.set_probe_for_test(source, &env);
    }

    /// The textures of the tiles this editor owns (provenance gate of the evidence images).
    #[cfg(test)]
    pub(crate) fn texture_ids_for_test(&self) -> Vec<egui::TextureId> {
        match &self.stage {
            Stage::Open(s) => s.thumb_tex.values().map(|(h, _)| h.id()).collect(),
            _ => Vec::new(),
        }
    }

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
            master: (1.0, false),
            autosave: None,
            db_path: None,
            recovery: Recovery::default(),
        }
    }

    /// Switches autosave and recovery on for the library database (started once, after the database is migrated).
    pub fn enable_projects(&mut self, db: PathBuf) {
        self.autosave = Autosave::start(&db).ok().map(Arc::new);
        self.recovery.refresh(&db);
        self.db_path = Some(db);
    }

    /// The list of stored edits of earlier runs (above the library); the window opens the clip when the user chooses "Wznów".
    pub fn recovery_ui(&mut self, ui: &mut egui::Ui) -> Option<ClipRef> {
        let a = self.autosave.clone();
        self.recovery
            .ui(ui, a.as_deref())
            .map(|crate::edit_project::RecoveryAction::Resume(c)| c)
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
                trf_ed("ed.a-previous-save-was", &[&self.unfinished.len()]),
            );
            for f in self.unfinished.iter().take(6) {
                ui.label(editor::jobs::describe(f));
            }
            ui.horizontal(|ui| {
                if abandoned > 0
                    && ui
                        .button(tr_ed("ed.delete-unfinished-files"))
                        .on_hover_text(tr_ed("ed.deletes-only-this-program"))
                        .clicked()
                {
                    choice = Some(true);
                }
                if ui.button(tr_ed("ed.keep-and-hide")).clicked() {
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
            self.notice = Some(trf_ed(
                "ed.removed-unfinished-files-kept",
                &[&r.removed_files.len(), &r.kept.len()],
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

    /// True when the open document differs from what was last saved or exported (or from the start of the session): closing the editor would lose it.
    #[must_use]
    pub fn has_unsaved_edit(&self) -> bool {
        matches!(&self.stage, Stage::Open(s) if s.ed.doc() != &s.baseline)
    }

    /// Test view of the listening state: the per-track preview mute flags and the solo track (never written to a file).
    #[cfg(test)]
    #[must_use]
    pub fn listen_state(&self) -> (Vec<bool>, Option<usize>) {
        match &self.stage {
            Stage::Open(s) => (
                s.ed.doc()
                    .tracks()
                    .iter()
                    .map(|t| t.preview_muted)
                    .collect(),
                s.solo,
            ),
            _ => (Vec::new(), None),
        }
    }

    /// Test view of the lanes under the timeline: whether the analysis still runs, and the columns the view LAST DREW for every track.
    #[cfg(test)]
    #[must_use]
    pub fn wave_probe(&self) -> Option<(bool, Vec<Vec<Column>>)> {
        match &self.stage {
            Stage::Open(s) => s.waves.as_ref().map(|w| (w.busy(), s.wave_cols.0.clone())),
            _ => None,
        }
    }

    /// Test view of the export queue (label and status of every job) and of the last result lines.
    #[cfg(test)]
    #[must_use]
    pub fn queue_probe(&self) -> String {
        match &self.stage {
            Stage::Open(s) => format!(
                "jobs {:?}; result {:?}",
                s.queue
                    .jobs()
                    .iter()
                    .map(|j| (j.label.clone(), format!("{:?}", j.status)))
                    .collect::<Vec<_>>(),
                s.result
            ),
            _ => String::new(),
        }
    }

    /// Test view of the output settings of the tracks as the document holds them: (in the file, level, level written).
    #[cfg(test)]
    #[must_use]
    pub fn output_state(&self) -> Vec<(bool, f32, bool)> {
        match &self.stage {
            Stage::Open(s) => {
                s.ed.doc()
                    .tracks()
                    .iter()
                    .map(|t| (t.include_in_output, t.preview_gain, t.bake_gain))
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// True while a save runs (the window must not close the source meanwhile).
    #[must_use]
    pub fn saving(&self) -> bool {
        matches!(&self.stage, Stage::Open(s) if s.save.is_some())
    }

    /// Asks a running save to stop (the window was asked to close meanwhile). The worker removes its temporary file; the window can then be closed.
    pub fn cancel_save(&self) {
        if let Stage::Open(s) = &self.stage {
            // waiting exports never start after this; they had written nothing
            s.queue_closed.store(true, Ordering::Relaxed);
            if let Some(run) = &s.save {
                run.cancel.cancel();
            }
        }
    }

    /// Starts opening `clip` for editing: the container scan runs on a worker thread.
    pub fn begin(&mut self, ctx: &egui::Context, clip: ClipRef) {
        self.notice = None;
        let Some(dir) = self.ffmpeg_dir.clone() else {
            self.notice = Some(tr_ed("ed.the-editor-needs-a"));
            return;
        };
        if self.saving() {
            self.notice = Some(tr_ed("ed.a-save-is-running"));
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
                let r = helper_path()
                    .ok_or_else(|| tr_ed("ed.mf-mediahelper-exe-was"))
                    .and_then(|h| {
                        std::fs::canonicalize(&dir)
                            .map_err(|e| trf_ed("ed.ffmpeg-folder", &[&e]))
                            .and_then(|d| Isolation::new_verified(&h, d))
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
            Err(e) => self.notice = Some(trf_ed("ed.the-analysis-thread-could", &[&e])),
        }
    }

    /// Leaves the editor (refused while a save runs). Nothing is written; the document is dropped.
    pub fn close(&mut self) -> bool {
        match &self.stage {
            Stage::Open(s) if s.save.is_some() => return false,
            Stage::Loading(l) => l.cancel.store(true, Ordering::Relaxed),
            _ => {}
        }
        if let Some(a) = &self.autosave {
            let _ = a.flush(Duration::from_millis(1500)); // the last change reaches the database before the session goes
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
                    s.project = SessionProject::open(
                        self.autosave.clone(),
                        self.db_path.as_deref(),
                        s.ed.doc(),
                    );
                    if self.recovery.auto_resume.take().as_deref() == Some(s.clip.identity.as_str())
                    {
                        s.resume_project();
                        // the edit is now the open session (its autosave continues the stored record): the offer is not shown again for it
                        if s.project.resumed_note.is_some() {
                            self.recovery.forget(&s.clip.identity);
                        }
                    }
                    out.open = Some(cmd);
                    self.stage = Stage::Open(Box::new(s));
                }
                Ok(Err(e)) => {
                    self.notice = Some(trf_ed("ed.the-file-could-not", &[&e]));
                    self.stage = Stage::Closed;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.notice = Some(tr_ed("ed.the-file-analysis-ended"));
                    self.stage = Stage::Closed;
                }
            }
        }
        if let Stage::Open(s) = &mut self.stage {
            out.rescan = s.poll_save();
            out.open_result = s.open_result.take();
        }
        out
    }

    /// Draws the editor (a bottom panel) and applies the user's input. `info` is the player's state; commands for the player go through `send`.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        info: &Info,
        preview: Option<&egui::TextureHandle>,
        send: &mut dyn FnMut(VCmd),
    ) {
        let mut close = false;
        match &mut self.stage {
            Stage::Closed => {}
            Stage::Loading(l) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(trf_ed(
                        "ed.analysing-the-container-s",
                        &[
                            &l.clip.name,
                            &format!("{:.0}", l.started.elapsed().as_secs_f32()),
                        ],
                    ));
                    if ui.button(tr_ed("ed.cancel")).clicked() {
                        close = true;
                    }
                });
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
            Stage::Open(s) => {
                s.master = self.master;
                if s.show(ui, info, preview, send) {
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
            // Task 021 (L-146): the playback session proves the closed GOP itself from the sample tables (`edit_core::gop`); the packet index is not a proof
            closed_gop: false,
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
        let baseline = doc.clone();
        let doc_for_project = doc.clone();
        // one verification (hashing) of the pinned FFmpeg set for both timeline services of this editor session
        let shared_tools = editor::exact::SharedTools::default();
        let thumbs = ffmpeg.and_then(|d| {
            TimelineThumbs::start_with_tools(
                d.to_path_buf(),
                clip.path.clone(),
                std::env::temp_dir().join("MomentForge-timeline-thumbs"),
                shared_tools.clone(),
            )
            .ok()
        });
        let waves = ffmpeg.and_then(|d| {
            let streams: Vec<i32> = p.audio_streams.iter().map(|(_, i)| *i).collect();
            TimelineWaves::start_with_tools(
                d.to_path_buf(),
                clip.path.clone(),
                std::env::temp_dir().join("MomentForge-timeline-waves"),
                streams,
                span,
                shared_tools.clone(),
            )
            .ok()
        });
        let s = Session {
            master: (1.0, false),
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
            queue: ExportQueue::new(),
            queue_active: None,
            queue_closed: AtomicBool::new(false),
            ctx_hint: None,
            export_dir: String::new(),
            registry_dir: None,
            preview_selection: true,
            tab: EdTab::Ranges,
            plan_sent: Vec::new(),
            tracks_sent: Vec::new(),
            drag: None,
            new_drag: None,
            press_pos: None,
            timeline_compact: false,
            solo: None,
            base_name: trf_ed("ed.cut", &[&stem]),
            confirm: None,
            blockers: Vec::new(),
            save: None,
            save_doc: None,
            baseline,
            published: Vec::new(),
            save_codec: None,
            open_result: None,
            result: None,
            msg: None,
            cursor: None,
            last_scrub: Instant::now(),
            scrub_last: None,
            view: (first.as_secs_f64(), span),
            thumbs,
            thumb_cache: TileCache::new(CACHE_BUDGET_BYTES),
            thumb_tex: HashMap::new(),
            thumb_frame: 0,
            project: SessionProject::open(None, None, &doc_for_project),
            waves,
            wave_cols: (Vec::new(), (u64::MAX, 0, 0, 0)),
        };
        (s, cmd)
    }

    /// View state worth keeping with the edit: cursor (quarter seconds), zoom and scroll (three decimals), so that mere playback or panning does not
    /// produce a write per frame.
    fn project_view(&self, info: &Info) -> ViewState {
        let (lo, hi) = self.bounds();
        let full = hi.checked_sub(lo).map_or(1.0, Time::as_secs_f64).max(0.001);
        let span = self.view.1.clamp(1e-6, full);
        let zoom = ((full / span) * 1000.0).round() / 1000.0;
        let scroll = if full - span > 1e-6 {
            ((self.view.0 - lo.as_secs_f64()) / (full - span)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let ms = (self.pos(info).as_secs_f64() * 1000.0 / 250.0).floor() * 250.0;
        ViewState {
            cursor: Time::from_millis(ms as i64),
            zoom: zoom.max(1.0),
            scroll: (scroll * 1000.0).round() / 1000.0,
        }
    }

    fn apply_project_view(&mut self, v: ViewState) {
        let (lo, hi) = self.bounds();
        let full = hi.checked_sub(lo).map_or(1.0, Time::as_secs_f64).max(0.001);
        let span = (full / v.zoom.max(1.0)).clamp(MIN_SPAN_SECS.min(full), full);
        self.view = clamp_view(
            (lo.as_secs_f64() + v.scroll * (full - span), span),
            lo.as_secs_f64(),
            full,
        );
    }

    fn project_tick(&mut self, info: &Info) {
        let view = self.project_view(info);
        let size = self.ed.doc().source().size;
        self.project.tick(self.ed.doc(), view, &self.clip, size);
    }

    /// Applies the held stored edit (one undo step) and restores the timeline view; the cursor follows when the player has the clip.
    fn resume_project(&mut self) {
        match self.project.resume(&mut self.ed) {
            Ok((r, view)) => {
                self.apply_project_view(view);
                self.selected = None;
                let skipped = if r.missing_tracks.is_empty() {
                    String::new()
                } else {
                    trf_ed(
                        "ed.skipped-settings-of-tracks",
                        &[&r.missing_tracks.join(", ")],
                    )
                };
                self.project.resumed_note =
                    Some(trf_ed("ed.restored-edit", &[&r.ranges, &skipped]));
            }
            Err(e) => self.msg = Some(e),
        }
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

    /// A FAST preview seek for dragging: the nearest random-access frame at or before `t` (cheap), never the exact frame. The exact seek is sent
    /// when the drag ends (`finish_scrub`), so the final picture and position are always exact.
    fn seek_preview(&mut self, t: Time, send: &mut dyn FnMut(VCmd)) {
        let (lo, hi) = self.bounds();
        let t = t.clamp(lo, hi);
        self.cursor = Some((t, Instant::now()));
        send(VCmd::SeekPreview { t: hns(t), tag: 0 });
    }

    /// Ends a drag that used preview seeks: one exact seek to the last pointer position (the displayed frame and the position become exact).
    fn finish_scrub(&mut self, send: &mut dyn FnMut(VCmd)) {
        if let Some(t) = self.scrub_last.take() {
            self.seek(t, send);
        }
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
                self.msg = Some(trf_ed(
                    "ed.not-possible",
                    &[&edit_error_text_in(&e, msg_lang())],
                ));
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
            self.msg = Some(tr_ed("ed.a-range-is-already"));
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
            self.msg = Some(tr_ed("ed.start-marked-move-on"));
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
            self.new_drag = None;
            self.pending_in = None;
        }
        let (lo, hi) = self.bounds();
        let full = hi.checked_sub(lo).map_or(1.0, Time::as_secs_f64).max(0.001);
        let anchor = self.pos(info).as_secs_f64();
        if take(ctx, Modifiers::NONE, Key::Plus) || take(ctx, Modifiers::NONE, Key::Equals) {
            self.view = zoom_view(self.view, lo.as_secs_f64(), full, 0.5, anchor);
        }
        if take(ctx, Modifiers::NONE, Key::Minus) {
            self.view = zoom_view(self.view, lo.as_secs_f64(), full, 2.0, anchor);
        }
        if take(ctx, Modifiers::NONE, Key::PageDown) {
            self.view = pan_view(self.view, lo.as_secs_f64(), full, self.view.1 * 0.5);
        }
        if take(ctx, Modifiers::NONE, Key::PageUp) {
            self.view = pan_view(self.view, lo.as_secs_f64(), full, -self.view.1 * 0.5);
        }
        if take(ctx, Modifiers::NONE, Key::Home) {
            self.view = fit_view(lo.as_secs_f64(), full);
        }
    }

    // ---- drawing -----------------------------------------------------------------------------------------------------------------------------

    /// Returns true when the user asks to leave the editor.
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        info: &Info,
        preview: Option<&egui::TextureHandle>,
        send: &mut dyn FnMut(VCmd),
    ) -> bool {
        let mut leave = false;
        let ctx = ui.ctx().clone();
        self.keys(&ctx, info, send);
        self.sync_player(info, send);
        self.project_tick(info);
        match self.project.banner(ui) {
            Some(HeldChoice::Resume) => self.resume_project(),
            Some(HeldChoice::Discard) => self.project.discard(&self.clip),
            None => {}
        }
        // Header (057): the way back, the title, the state of the PROJECT autosave, shortcuts, undo / redo and the one clear entry to saving.
        // "Close the editor" only leaves the editor (the edit stays stored by the autosave); making a film is the separate "Zapis i eksport…".
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.save.is_none(),
                    egui::Button::new(tr_ed("ed.close-editor")),
                )
                .on_hover_text(tr_ed("ed.back-to-the-library"))
                .clicked()
            {
                leave = true;
            }
            // the buttons take their place first; the name gets what is left and is cut there, so it can never lie under them
            let wide_header = ui.available_width() > 1100.0;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !self.ed.doc().is_empty(),
                        crate::theme::primary_button(tr_ed("ed.save-and-export")),
                    )
                    .on_hover_text(tr_ed("ed.goes-to-to-file"))
                    .clicked()
                {
                    self.tab = EdTab::ToFile;
                }
                if ui
                    .add_enabled(self.ed.can_redo(), egui::Button::new(tr_ed("ed.redo")))
                    .on_hover_text("Ctrl+Y / Ctrl+Shift+Z")
                    .clicked()
                {
                    self.ed.redo();
                }
                if ui
                    .add_enabled(self.ed.can_undo(), egui::Button::new(tr_ed("ed.undo")))
                    .on_hover_text("Ctrl+Z")
                    .clicked()
                {
                    self.ed.undo();
                }
                ui.menu_button(tr_ed("ed.shortcuts"), |ui| {
                    ui.set_max_width(340.0);
                    ui.colored_label(GREY, tr_ed("ed.space-play-frame-shift"));
                });
                if !info.backend.is_empty() && wide_header {
                    ui.colored_label(
                        GREY,
                        trf_ed("ed.preview", &[&crate::video::backend_name(&info.backend)]),
                    );
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    // a narrow window keeps the autosave text only when it is a problem (errors or a held edit): a failing autosave is never hidden
                    let status = self.project.status_text().filter(|s| {
                        wide_header
                            || self.project.is_held()
                            || s.contains("błędów")
                            || s.contains("errors")
                    });
                    let reserve = if status.is_some() { 190.0 } else { 0.0 };
                    let name_w = (ui.available_width() - reserve).max(0.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(name_w, ui.spacing().interact_size.y),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(self.clip.name.as_str())
                                        .strong()
                                        .size(18.0),
                                )
                                .truncate(),
                            )
                            .on_hover_text(self.clip.name.as_str());
                        },
                    );
                    if let Some(t) = status {
                        ui.weak(t);
                    }
                });
            });
        });
        let notes = match msg_lang() {
            MsgLang::Pl => &self.opened.prepared.notes,
            MsgLang::En => &self.opened.prepared.notes_en,
        };
        for n in notes {
            ui.colored_label(GREY, n);
        }
        // the timeline takes the full width at the bottom, the tools the right column, the picture and its single transport the rest
        // a short window gives the save step the whole height
        if self.tab != EdTab::ToFile || ui.ctx().content_rect().height() >= 600.0 {
            egui::Panel::bottom("ed-timeline")
                .resizable(false)
                .show(ui, |ui| {
                    self.timeline(ui, info, send);
                });
        }
        let tools_w = (ui.available_width() * 0.34).clamp(260.0, 342.0);
        egui::Panel::right("ed-tools")
            .resizable(false)
            .exact_size(tools_w)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (t, label) in [
                        (EdTab::Ranges, &tr_ed("ed.ranges")),
                        (EdTab::Listen, &tr_ed("ed.listen")),
                        (EdTab::ToFile, &tr_ed("ed.to-file")),
                    ] {
                        ui.selectable_value(&mut self.tab, t, label);
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tab {
                        EdTab::Ranges => self.ranges_table(ui, info, send),
                        EdTab::Listen => {
                            if master_controls(ui, &mut self.master).0 {
                                send(VCmd::SetMaster {
                                    gain: self.master.0,
                                    muted: self.master.1,
                                });
                            }
                            self.tracks_panel(ui, TrackPart::Listen);
                        }
                        EdTab::ToFile => self.tracks_panel(ui, TrackPart::File),
                    });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 4)))
            .show(ui, |ui| {
                if self.tab == EdTab::ToFile {
                    self.save_step(ui, &ctx);
                    return;
                }
                // two lines of controls on a narrow window; the picture gives way, so that the lower line is never under the timeline
                let transport_h = if ui.available_width() < 520.0 {
                    64.0
                } else {
                    40.0
                };
                let avail = ui.available_size();
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(avail.x, (avail.y - transport_h).max(44.0)),
                    Sense::hover(),
                );
                ui.painter().rect_filled(rect, 10.0, Color32::BLACK);
                if let (Some(t), true) = (preview, info.open) {
                    let sz = t.size_vec2();
                    let s = (rect.width() / sz.x).min(rect.height() / sz.y);
                    ui.painter().image(
                        t.id(),
                        Rect::from_center_size(rect.center(), sz * s),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                self.transport(ui, info, send);
            });
        self.dialogs(&ctx);
        if info.playing || self.save.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        leave
    }

    /// Keeps the player in step with the document: the preview plan and the per-track preview mute/gain.
    fn sync_player(&mut self, info: &Info, send: &mut dyn FnMut(VCmd)) {
        if info.open
            && let Some(c) = self.project.pending_cursor.take()
        {
            self.seek(c, send); // the cursor of a resumed edit
        }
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
                .enumerate()
                .map(|(i, t)| {
                    (
                        t.preview_gain,
                        preview_silent(t.preview_muted, self.solo, i),
                    )
                })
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
                .add_enabled(info.open, egui::Button::new(tr_ed("ed.frame")))
                .on_hover_text(tr_ed("ed.left-arrow"))
                .clicked()
            {
                self.step_frame(info, -1, send);
            }
            if ui
                .add_enabled(
                    info.open,
                    egui::Button::new(if info.playing {
                        tr_ed("ed.pause")
                    } else {
                        tr_ed("ed.play")
                    }),
                )
                .on_hover_text(tr_ed("ed.space"))
                .clicked()
            {
                send(if info.playing {
                    VCmd::Pause
                } else {
                    VCmd::Play
                });
            }
            if ui
                .add_enabled(info.open, egui::Button::new(tr_ed("ed.frame-2")))
                .on_hover_text(tr_ed("ed.right-arrow"))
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
            ui.radio_value(&mut self.preview_selection, false, tr_ed("ed.original"))
                .on_hover_text(tr_ed("ed.preview-of-the-whole"));
            ui.radio_value(
                &mut self.preview_selection,
                true,
                tr_ed("ed.selected-ranges"),
            )
            .on_hover_text(tr_ed("ed.preview-without-the-discarded"));
        });
        if info.plan_jumps > 0 && self.preview_selection {
            ui.colored_label(
                GREY,
                trf_ed("ed.skipped-discarded-parts-times", &[&info.plan_jumps]),
            );
        }
        if let Some(e) = &info.error {
            ui.colored_label(WARN, trf_ed("ed.player", &[&e]));
        }
        if let Some(n) = &info.seek_notice {
            ui.colored_label(WARN, n.render());
        }
    }

    /// Thumbnails in the band of the timeline: the tiles of the visible window on the grid of the current zoom; a placeholder where a tile is not there
    /// yet. Playing or saving holds the helper (the player has priority). A thumbnail is the key frame near that place, never the frame of a cut.
    fn draw_thumbs(
        &mut self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        band: Rect,
        lo_s: f64,
        full: f64,
        info: &Info,
    ) {
        let (v0, vspan) = self.view;
        let px_per_s = f64::from(band.width()) / vspan.max(1e-9);
        // the step is chosen for the FULL band also when the timeline is low: the same tiles, cropped vertically, so shrinking decodes nothing new
        let tile_px = f64::from(TIMELINE_H - 30.0) * f64::from(TILE_W) / f64::from(TILE_H);
        let step = step_ms_for(px_per_s, tile_px);
        let idx = visible_indices(v0 - lo_s, vspan, step, 0.0, full);
        let key = |i: i64| TileKey {
            step_ms: step,
            index: i,
        };
        if let Some(svc) = self.thumbs.as_ref() {
            svc.set_hold(info.playing || self.save.is_some());
            for (k, rgb) in svc.take_done() {
                for gone in self.thumb_cache.insert(k, rgb) {
                    self.thumb_tex.remove(&gone);
                }
            }
            let missing: Vec<i64> = idx
                .iter()
                .copied()
                .filter(|i| !self.thumb_cache.contains(&key(*i)))
                .collect();
            svc.want(step, &missing);
            if svc.busy() {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        }
        self.thumb_frame += 1;
        let frame = self.thumb_frame;
        for i in &idx {
            let k = key(*i);
            let x0 = band.min.x + ((lo_s + k.time_s() - v0) / vspan) as f32 * band.width();
            let w = (f64::from(step) / 1000.0 * px_per_s) as f32; // the tile fills its whole step; a wider step crops the picture vertically
            let full_r =
                Rect::from_min_size(Pos2::new(x0, band.min.y), Vec2::new(w, band.height()));
            let r = full_r.intersect(band);
            if r.width() <= 0.5 || w <= 0.5 {
                continue;
            }
            if !self.thumb_tex.contains_key(&k)
                && let Some(rgb) = self.thumb_cache.get(&k)
            {
                let img = egui::ColorImage::from_rgb([TILE_W as usize, TILE_H as usize], rgb);
                let h = ui.ctx().load_texture(
                    format!("tl{}-{}", k.step_ms, k.index),
                    img,
                    egui::TextureOptions::LINEAR,
                );
                self.thumb_tex.insert(k, (h, frame));
            }
            let _ = self.thumb_cache.get(&k); // on screen = recently used
            if let Some((h, used)) = self.thumb_tex.get_mut(&k) {
                *used = frame;
                let shown_h = (band.height() / (w * TILE_H as f32 / TILE_W as f32)).min(1.0);
                let uv = Rect::from_min_max(
                    Pos2::new((r.min.x - x0) / w, (1.0 - shown_h) / 2.0),
                    Pos2::new((r.max.x - x0) / w, (1.0 + shown_h) / 2.0),
                );
                painter.image(h.id(), r, uv, Color32::WHITE);
            } else {
                painter.rect_filled(r.shrink(1.0), 2.0, crate::theme::BG_CARD);
            }
        }
        while self.thumb_tex.len() > MAX_THUMB_TEXTURES {
            let Some(old) = self
                .thumb_tex
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(k, _)| *k)
            else {
                break;
            };
            self.thumb_tex.remove(&old);
        }
    }

    /// One lane per audio track under the timeline: the RAW envelope of the source (never the preview gain or mute; a muted track is only dimmed),
    /// on the same time axis as the timeline, filled in gradually. A track that starts later shows a flat line before its first sample.
    fn draw_wave_lanes(&mut self, ui: &mut egui::Ui, rect: Rect, lo_s: f64, info: &Info) {
        let Some(w) = self.waves.as_ref() else {
            return;
        };
        w.set_hold(info.playing || self.save.is_some());
        let (v0, vspan) = self.view;
        w.set_view(v0 - lo_s, vspan);
        let n = w.tracks();
        let (lane_h, name_size) = if self.timeline_compact {
            (LANE_H_LOW, 9.0)
        } else {
            (LANE_H, 11.0)
        };
        let (resp, painter) = ui
            .horizontal(|ui| {
                ui.add_space(LANE_NAMES_W);
                ui.allocate_painter(
                    Vec2::new(rect.width(), lane_h * n as f32 + 2.0),
                    Sense::hover(),
                )
            })
            .inner;
        let top = resp.rect.min.y;
        let names = ui.painter().clone();
        let px = rect.width().max(1.0) as usize;
        let key = (w.version(), v0.to_bits(), vspan.to_bits(), px);
        if self.wave_cols.1 != key {
            self.wave_cols = (
                (0..n).map(|k| w.columns(k, v0 - lo_s, vspan, px)).collect(),
                key,
            );
        }
        if w.busy() {
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        }
        let muted: Vec<bool> = self
            .ed
            .doc()
            .tracks()
            .iter()
            .map(|t| t.preview_muted)
            .collect();
        for (k, cols) in self.wave_cols.0.iter().enumerate() {
            let lane = Rect::from_min_size(
                Pos2::new(rect.min.x, top + lane_h * k as f32),
                Vec2::new(rect.width(), lane_h - 2.0),
            );
            painter.rect_filled(lane, 2.0, crate::theme::BG_INPUT);
            let mid = lane.center().y;
            let half = lane.height() / 2.0 - 1.0;
            let color = if muted.get(k).copied().unwrap_or(false) {
                crate::theme::TEXT_DISABLED
            } else {
                crate::theme::WAVE
            };
            painter.line_segment(
                [Pos2::new(lane.min.x, mid), Pos2::new(lane.max.x, mid)],
                Stroke::new(1.0, crate::theme::BORDER),
            );
            for (j, c) in cols.iter().enumerate() {
                if let Column::Range(lo, hi) = c {
                    let x = lane.min.x + j as f32 + 0.5;
                    let y0 = mid - f32::from(*hi) / 127.0 * half;
                    let y1 = mid - f32::from(*lo) / 127.0 * half;
                    painter.line_segment(
                        [
                            Pos2::new(x, y0.min(y1 - 1.0)),
                            Pos2::new(x, y1.max(y0 + 1.0)),
                        ],
                        Stroke::new(1.0, color),
                    );
                }
            }
            names.text(
                Pos2::new(lane.min.x - 8.0, lane.center().y),
                Align2::RIGHT_CENTER,
                trf_ed("ed.track-2", &[&(k + 1)]),
                FontId::proportional(name_size),
                GREY,
            );
            let x =
                lane.min.x + ((self.pos(info).as_secs_f64() - v0) / vspan) as f32 * lane.width();
            if x >= lane.min.x && x <= lane.max.x {
                painter.line_segment(
                    [Pos2::new(x, lane.min.y), Pos2::new(x, lane.max.y)],
                    Stroke::new(1.0, crate::theme::PLAYHEAD),
                );
            }
        }
    }

    fn timeline(&mut self, ui: &mut egui::Ui, info: &Info, send: &mut dyn FnMut(VCmd)) {
        let (lo, hi) = self.bounds();
        let full = hi.checked_sub(lo).map_or(1.0, Time::as_secs_f64).max(0.001);
        let lo_s = lo.as_secs_f64();
        self.view = clamp_view(self.view, lo_s, full); // the window always stays inside the clip (also after a new clip is opened)
        self.timeline_toolbar(ui, info, (lo_s, full));
        let (h, band_top, band_bottom) = if self.timeline_compact {
            (TIMELINE_H_LOW, 14.0, 3.0)
        } else {
            (TIMELINE_H, 24.0, 6.0)
        };
        let (resp, painter) = ui
            .horizontal(|ui| {
                ui.add_space(LANE_NAMES_W);
                ui.allocate_painter(Vec2::new(ui.available_width(), h), Sense::click_and_drag())
            })
            .inner;
        // the timeline is the seek bar of the editor: a named control with a stable id (the position as a fraction of the clip)
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Slider, true, tr_ed("ed.timeline-seeking"))
        });
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_author_id("mf.ed.timeline".to_string()));
        let rect = resp.rect;
        if let Some(p) = ui.input(|i| last_primary_press(&i.events)) {
            self.press_pos = Some(p);
        }
        let origin = drag_origin(
            self.press_pos,
            ui.input(|i| i.pointer.press_origin()),
            resp.interact_pointer_pos(),
        );
        // L-144 (1): a remembered press must not outlive the button, otherwise a later drag without its own press event would start at an old click
        if !ui.input(|i| i.pointer.any_down()) {
            self.press_pos = None;
        }
        let (v0, vspan) = self.view;
        let x_of = |t: f64| rect.min.x + ((t - v0) / vspan) as f32 * rect.width();
        let t_of = |x: f32| v0 + f64::from((x - rect.min.x) / rect.width().max(1.0)) * vspan;
        painter.rect_filled(rect, 2.0, crate::theme::BG_INPUT);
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
            Pos2::new(rect.min.x, rect.min.y + band_top),
            Pos2::new(rect.max.x, rect.max.y - band_bottom),
        );
        self.draw_thumbs(ui, &painter, band, lo_s, full, info);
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
            // translucent: the thumbnails stay visible under a range
            painter.rect_filled(
                r,
                2.0,
                if sel {
                    RANGE_SEL.gamma_multiply(0.55)
                } else {
                    RANGE_FILL.gamma_multiply(0.45)
                },
            );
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
                Stroke::new(2.0, crate::theme::SUCCESS),
            );
        }
        // playhead
        let px = x_of(self.pos(info).as_secs_f64());
        if px >= rect.min.x && px <= rect.max.x {
            painter.line_segment(
                [Pos2::new(px, rect.min.y), Pos2::new(px, rect.max.y)],
                Stroke::new(2.0, crate::theme::PLAYHEAD),
            );
        }
        // zoom with the wheel around the pointer; scroll sideways = pan
        if resp.hovered() {
            let (scroll, pointer) = ui.input(|i| (i.smooth_scroll_delta, i.pointer.hover_pos()));
            if scroll.y.abs() > 0.5 {
                let anchor = pointer.map_or(v0 + vspan / 2.0, |p| t_of(p.x));
                let factor = (1.0 - f64::from(scroll.y) * 0.002).clamp(0.5, 2.0);
                self.view = zoom_view(self.view, lo.as_secs_f64(), full, factor, anchor);
            } else if scroll.x.abs() > 0.5 {
                let delta = -f64::from(scroll.x) / f64::from(rect.width().max(1.0)) * vspan;
                self.view = pan_view(self.view, lo.as_secs_f64(), full, delta);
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
            && let Some(p) = origin
            && let Some(g) = near(p.x, &self.ed)
        {
            self.ed.begin_gesture();
            self.selected = Some(g.0);
            self.drag = Some(g);
        }
        // a drag that starts on an EMPTY part of the band (not on a boundary, not inside a range, not on the ruler) draws a new range
        if resp.drag_started()
            && self.drag.is_none()
            && let Some(p) = origin
            && p.y >= band.min.y
            && near(p.x, &self.ed).is_none()
        {
            let t0 = self.snap(from_secs_f64(t_of(p.x)));
            let gap = self
                .ed
                .doc()
                .free_gaps()
                .into_iter()
                .find(|g| g.start() <= t0 && t0 < g.end());
            if let Some(g) = gap {
                self.new_drag = Some((t0, t0, g.start(), g.end()));
                self.msg = None;
            }
        }
        if let (Some((a, _, glo, ghi)), Some(p)) = (self.new_drag, resp.interact_pointer_pos()) {
            let cur = self.snap(from_secs_f64(t_of(p.x)));
            self.new_drag = Some((a, cur, glo, ghi));
            if let Some((lo_t, hi_t)) = new_range_bounds(a, cur, glo, ghi) {
                let r = Rect::from_min_max(
                    Pos2::new(x_of(lo_t.as_secs_f64()).max(band.min.x), band.min.y),
                    Pos2::new(x_of(hi_t.as_secs_f64()).min(band.max.x), band.max.y),
                );
                painter.rect_filled(r, 2.0, RANGE_SEL.gamma_multiply(0.5));
                painter.rect_stroke(r, 2.0, Stroke::new(2.0, Color32::WHITE), StrokeKind::Inside);
                painter.text(
                    Pos2::new(r.min.x + 4.0, r.min.y + 2.0),
                    Align2::LEFT_TOP,
                    format_time(hi_t.checked_sub(lo_t).unwrap_or(Time::ZERO)),
                    FontId::monospace(11.0),
                    Color32::WHITE,
                );
            }
            // fast preview while dragging: the playhead follows at most every 120 ms; the exact seek comes when the button is released
            self.scrub_last = Some(cur);
            if info.open && self.last_scrub.elapsed() > Duration::from_millis(120) {
                self.last_scrub = Instant::now();
                self.seek_preview(cur, send);
            }
        } else if let (Some((id, g)), Some(p)) = (self.drag, resp.interact_pointer_pos()) {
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
                .map(|e| trf_ed("ed.not-possible", &[&edit_error_text_in(&e, msg_lang())]));
            self.scrub_last = Some(t);
            if info.open && self.last_scrub.elapsed() > Duration::from_millis(120) {
                self.last_scrub = Instant::now();
                self.seek_preview(t, send);
            }
        } else if self.drag.is_none()
            && self.new_drag.is_none()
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
            let t = self.snap(t);
            if resp.clicked() {
                // a click is a single, exact request
                self.last_scrub = Instant::now();
                self.scrub_last = None;
                self.seek(t, send);
            } else {
                self.scrub_last = Some(t);
                if self.last_scrub.elapsed() > Duration::from_millis(80) {
                    self.last_scrub = Instant::now();
                    self.seek_preview(t, send);
                }
            }
        }
        if resp.drag_stopped()
            && let Some((a, cur, glo, ghi)) = self.new_drag.take()
        {
            match new_range_bounds(a, cur, glo, ghi) {
                Some((s, e)) => {
                    if let Some(id) = self.apply(|d| d.add(s, e)) {
                        self.selected = Some(id);
                        self.result = None;
                    }
                    self.scrub_last = None;
                    self.seek(e, send); // exact seek at the commit
                }
                None => self.msg = Some(tr_ed("ed.drag-too-short-no")),
            }
        }
        if resp.drag_stopped() {
            self.finish_scrub(send); // the preview seeks of the drag end in ONE exact seek (no exact seek is owed after a commit that already seeked)
        }
        if resp.drag_stopped() && self.drag.take().is_some() {
            self.ed.end_gesture(true);
            self.result = None;
        }
        self.draw_wave_lanes(ui, rect, lo_s, info);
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

    /// Zoom buttons, fit-to-width, a scroll bar while zoomed, the length of the clip and facts about the selected range.
    fn timeline_toolbar(&mut self, ui: &mut egui::Ui, info: &Info, (lo, full): (f64, f64)) {
        ui.horizontal_wrapped(|ui| {
            let (label, hint) = if self.timeline_compact {
                (
                    tr_ed("ed.timeline-expand"),
                    tr_ed("ed.timeline-expand-hint"),
                )
            } else {
                (
                    tr_ed("ed.timeline-shrink"),
                    tr_ed("ed.timeline-shrink-hint"),
                )
            };
            if ui.button(label).on_hover_text(hint).clicked() {
                self.timeline_compact = !self.timeline_compact;
            }
            let anchor = self.pos(info).as_secs_f64();
            if ui
                .button("+")
                .on_hover_text(tr_ed("ed.zoom-in-the-timeline"))
                .clicked()
            {
                self.view = zoom_view(self.view, lo, full, 0.5, anchor);
            }
            if ui
                .button("−")
                .on_hover_text(tr_ed("ed.zoom-out-the-timeline"))
                .clicked()
            {
                self.view = zoom_view(self.view, lo, full, 2.0, anchor);
            }
            if ui
                .button(tr_ed("ed.fit"))
                .on_hover_text(tr_ed("ed.the-whole-clip-across"))
                .clicked()
            {
                self.view = fit_view(lo, full);
            }
            let zoom = full / self.view.1.max(1e-6);
            ui.colored_label(GREY, format!("×{zoom:.1}"));
            ui.colored_label(
                GREY,
                trf_ed("ed.clip-length", &[&format_time(from_secs_f64(full))]),
            );
            if let Some((_, r)) = self.selected_range() {
                let len = r.end().checked_sub(r.start()).unwrap_or(Time::ZERO);
                ui.label(trf_ed(
                    "ed.selected-range-duration",
                    &[
                        &format_time(r.start()),
                        &format_time(r.end()),
                        &format_time(len),
                    ],
                ));
            }
        });
        if self.view.1 < full - 1e-6 {
            // zoomed: a scroll bar over the whole clip
            let max_start = (lo + full - self.view.1).max(lo);
            let mut start = self.view.0;
            let r = ui.add(
                egui::Slider::new(&mut start, lo..=max_start)
                    .show_value(false)
                    .trailing_fill(false),
            );
            if r.changed() {
                self.view = clamp_view((start, self.view.1), lo, full);
            }
        }
    }

    fn ranges_table(&mut self, ui: &mut egui::Ui, info: &Info, send: &mut dyn FnMut(VCmd)) {
        let n = self.ed.doc().len();
        let total = self.ed.doc().total_duration();
        ui.horizontal_wrapped(|ui| {
            ui.strong(trf_ed("ed.ranges-2", &[&n]));
            ui.label(trf_ed("ed.total-result-time", &[&format_time(total)]));
            if ui.button(tr_ed("ed.add-range-at-cursor")).clicked() {
                self.add_at_cursor(info);
            }
            if ui
                .add_enabled(
                    self.selected.is_some(),
                    egui::Button::new(tr_ed("ed.delete-selected-delete")),
                )
                .clicked()
                && let Some(id) = self.selected.take()
            {
                self.apply(|d| d.remove_range(id).map(|_| ()));
            }
            if ui
                .add_enabled(n > 0, egui::Button::new(tr_ed("ed.delete-all")))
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
            ui.colored_label(WARN, tr_ed("ed.no-ranges-play-shows"));
            ui.colored_label(GREY, tr_ed("ed.set-the-cursor-and"));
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
            ui.label(trf_ed("ed.range", &[&(i + 1)]));
            ui.horizontal_wrapped(|ui| {
                let field = |ui: &mut egui::Ui, name: &str, text: &mut String| {
                    ui.vertical(|ui| {
                        ui.label(name);
                        ui.add(
                            egui::TextEdit::singleline(text)
                                .desired_width(104.0)
                                .font(FontId::monospace(13.0)),
                        )
                    })
                    .inner
                };
                let a = field(ui, &tr_ed("ed.start"), &mut self.start_text);
                let b = field(ui, &tr_ed("ed.end"), &mut self.end_text);
                ui.allocate_ui(Vec2::new(104.0, 38.0), |ui| {
                    ui.vertical(|ui| {
                        ui.label(tr_ed("ed.length"));
                        ui.monospace(format_time(r.duration()));
                    });
                });
                ui.end_row();
                // the frame in which a field LOSES focus (Enter, Tab, a click elsewhere) is the frame that applies the typed text: the fields are
                // refreshed from the document only when neither has focus and neither just lost it (056C: refreshing first discarded every typed time)
                if !a.has_focus() && !b.has_focus() && !a.lost_focus() && !b.lost_focus() {
                    self.start_text = format_time(r.start());
                    self.end_text = format_time(r.end());
                }
                if a.lost_focus() && self.start_text != format_time(r.start()) {
                    match parse_time(&self.start_text) {
                        Ok(t) => {
                            self.apply(|d| d.set_start(id, t));
                        }
                        Err(e) => self.msg = Some(trf_ed("ed.start-2", &[&e])),
                    }
                }
                if b.lost_focus() && self.end_text != format_time(r.end()) {
                    match parse_time(&self.end_text) {
                        Ok(t) => {
                            self.apply(|d| d.set_end(id, t));
                        }
                        Err(e) => self.msg = Some(trf_ed("ed.end-2", &[&e])),
                    }
                }
                let here = self.snap(self.pos(info));
                if ui
                    .button(tr_ed("ed.start-here"))
                    .on_hover_text(tr_ed("ed.set-the-start-to"))
                    .clicked()
                {
                    self.apply(|d| d.set_start(id, here));
                }
                if ui
                    .button(tr_ed("ed.end-here"))
                    .on_hover_text(tr_ed("ed.set-the-end-to"))
                    .clicked()
                {
                    self.apply(|d| d.set_end(id, here));
                }
            });
            ui.colored_label(GREY, tr_ed("ed.time-h-mm-ss"));
        }
    }

    fn tracks_panel(&mut self, ui: &mut egui::Ui, part: TrackPart) {
        let tracks = self.ed.doc().tracks().to_vec();
        ui.strong(match part {
            TrackPart::Listen => trf_ed("ed.listening-tracks", &[&tracks.len()]),
            TrackPart::File => trf_ed("ed.sound-tracks-in-the", &[&tracks.len()]),
        });
        if tracks.is_empty() {
            ui.colored_label(GREY, tr_ed("ed.the-file-has-no"));
            return;
        }
        ui.colored_label(
            GREY,
            match part {
                TrackPart::Listen => tr_ed("ed.mute-and-solo-work"),
                TrackPart::File => tr_ed("ed.choose-which-tracks-go"),
            },
        );
        // only an export offers "no audio" and "one mix"; the fast and the exact save keep the chosen tracks separate
        let audio = if self.kind == SaveKind::Export {
            self.export.audio_mode()
        } else {
            export_core::request::AudioMode::Separate
        };
        if part == TrackPart::File && audio == export_core::request::AudioMode::None {
            for line in track_effects(&tracks, audio) {
                ui.colored_label(WARN, line);
            }
        } else if part == TrackPart::File {
            let kept: Vec<String> = tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| t.include_in_output)
                .map(|(i, _)| (i + 1).to_string())
                .collect();
            let dropped: Vec<String> = tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| !t.include_in_output)
                .map(|(i, _)| (i + 1).to_string())
                .collect();
            ui.label(trf_ed(
                "ed.to-file-left-out",
                &[
                    &if kept.is_empty() {
                        tr_ed("ed.none")
                    } else {
                        trf_ed("ed.tracks", &[&kept.join(", ")])
                    },
                    &if dropped.is_empty() {
                        tr_ed("ed.none")
                    } else {
                        trf_ed("ed.tracks", &[&dropped.join(", ")])
                    },
                ],
            ));
            for line in track_effects(&tracks, audio) {
                ui.label(line);
            }
            if tracks.iter().any(bakes_a_level) {
                ui.colored_label(WARN, reencode_note());
            }
        }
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
                .map(|d| (hns(d) as f64 / 1e4).round() as i64);
            let off_text = off.map_or(tr_ed("ed.position-unknown"), |ms| {
                trf_ed("ed.first-packet-ms-relative", &[&format!("{:+}", ms)])
            });
            let (mut muted, mut gain, mut inc, mut bake) = (
                t.preview_muted,
                t.preview_gain,
                t.include_in_output,
                t.bake_gain,
            );
            let mut solo = self.solo == Some(i);
            let (mut gesture_start, mut gesture_end) = (false, false);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(trf_ed("ed.track-2", &[&(i + 1)])).strong());
                    if off.is_none_or(|ms| ms.abs() > 100) {
                        ui.colored_label(WARN, &off_text);
                    }
                    if !inc {
                        ui.colored_label(WARN, tr_ed("ed.not-written-to-the"));
                    }
                });
                if part == TrackPart::Listen {
                    egui::CollapsingHeader::new(tr_ed("ed.details"))
                        .id_salt(("trk-listen", i))
                        .show(ui, |ui| {
                            ui.colored_label(GREY, &off_text);
                        });
                    let (m, soloed, g) = listen_controls(ui, &mut muted, &mut solo, &mut gain);
                    gesture_start |= g.drag_started();
                    gesture_end |= g.drag_stopped();
                    if m.changed() {
                        self.apply(|d| d.set_preview_muted(&t.id, muted));
                    }
                    if soloed.changed() {
                        self.solo = solo.then_some(i);
                    }
                    if g.changed() {
                        self.apply(|d| d.set_preview_gain(&t.id, gain));
                    }
                }
                if part == TrackPart::File {
                    ui.horizontal_wrapped(|ui| {
                        let c = ui.checkbox(&mut inc, tr_ed("ed.include-in-the-file"));
                        let b = ui
                            .checkbox(&mut bake, tr_ed("ed.save-volume-permanently"))
                            .on_hover_text(tr_ed("ed.burns-the-set-volume"));
                        if c.changed() {
                            self.apply(|d| d.set_include_in_output(&t.id, inc));
                        }
                        if b.changed() {
                            self.apply(|d| d.set_bake_gain(&t.id, bake));
                        }
                    });
                    egui::CollapsingHeader::new(tr_ed("ed.technical-details"))
                        .id_salt(("trk-detail", i))
                        .show(ui, |ui| {
                            ui.colored_label(GREY, &off_text);
                            ui.colored_label(GREY, trf_ed("ed.identifier-in-the-file", &[&t.id]));
                        });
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
    /// The step "save / export": as wide as the place of the picture, with a way back to it.
    fn save_step(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if ui.button(tr_ed("ed.back-to-preview")).clicked() {
            self.tab = EdTab::Ranges;
        }
        egui::ScrollArea::vertical()
            .id_salt("save-step")
            .auto_shrink([false, false])
            .show(ui, |ui| self.save_panel(ui, ctx));
    }

    fn save_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.strong(tr_ed("ed.save"));
        self.ctx_hint = Some(ctx.clone());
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
                        .text(trf_ed("ed.file-of", &[&(p.file + 1), &p.files, &phase])),
                );
                ui.label(format!("{:.0} s", run.started.elapsed().as_secs_f32()));
                let stop = if self.kind == SaveKind::Export {
                    &tr_ed("ed.cancel-export")
                } else {
                    &tr_ed("ed.cancel-save")
                };
                if ui.button(stop).clicked() {
                    run.cancel.cancel();
                }
            });
            if let Ok(s) = run.status.lock()
                && !s.is_empty()
            {
                ui.colored_label(GREY, s.as_str());
            }
            // an export can be prepared and queued while another one runs; every other kind of save waits
            if self.kind != SaveKind::Export {
                return;
            }
        }
        if self.kind == SaveKind::Export {
            self.queue_ui(ui);
        }
        // never wider than the column of the step: a wider field would push its neighbours out of the window
        let column = (ui.available_width() - 12.0).max(80.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr_ed("ed.name"));
            let name = ui.add(
                egui::TextEdit::singleline(&mut self.base_name).desired_width(column.min(260.0)),
            );
            ui.ctx().accesskit_node_builder(name.id, |n| {
                n.set_author_id("mf.ed.save-name".to_string())
            });
            if self.kind == SaveKind::Export {
                ui.label(tr_ed("ed.folder"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.export_dir)
                        .hint_text(tr_ed("ed.folder-of-the-source"))
                        .desired_width(column.min(300.0)),
                );
            }
        });
        if self.kind != SaveKind::Export {
            // 056C: on its own line (inside the wrapped row above the long path was drawn over the name field)
            // wraps: a long folder path must not run under the track column
            ui.add(
                egui::Label::new(
                    egui::RichText::new(trf_ed(
                        "ed.saving-to-the-folder",
                        &[&self
                            .clip
                            .path
                            .parent()
                            .map_or(String::new(), |p| p.display().to_string())],
                    ))
                    .color(GREY),
                )
                .wrap(),
            );
        }
        let film = self.ed.doc().total_duration();
        ui.strong(trf_ed("ed.video-length-of-the", &[&format_time(film)]));
        let mode = self.ed.doc().mode();
        ui.horizontal_wrapped(|ui| {
            let mut m = mode;
            ui.radio_value(&mut m, SaveMode::Joined, tr_ed("ed.one-clip-from-all"));
            ui.radio_value(&mut m, SaveMode::Separate, tr_ed("ed.a-separate-clip-from"));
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
                tr_ed("ed.fast-save-copying-no"),
            )
            .on_hover_text(tr_ed("ed.no-quality-loss-and"));
            ui.radio_value(
                &mut self.kind,
                SaveKind::Exact,
                tr_ed("ed.exact-save-to-the"),
            )
            .on_hover_text(tr_ed("ed.the-picture-is-decoded"));
            ui.radio_value(
                &mut self.kind,
                SaveKind::Export,
                tr_ed("ed.export-format-size-frames"),
            )
            .on_hover_text(tr_ed("ed.re-encodes-with-the"));
        });
        // what each kind costs, in one line (the measured facts of Task 019: a re-encode is slower and its video can be larger than the source's)
        ui.label(
            egui::RichText::new(match self.kind {
                SaveKind::Fast => tr_ed("ed.copies-the-streams-very"),
                SaveKind::Exact => tr_ed("ed.re-encodes-boundaries-exact"),
                SaveKind::Export => tr_ed("ed.re-encodes-with-the-2"),
            })
            .small()
            .color(crate::theme::TEXT_DIM),
        );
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
                ui.label(tr_ed("ed.when-a-boundary-does"));
                ui.radio_value(
                    &mut self.policy,
                    SnapPolicy::Cover,
                    tr_ed("ed.include-the-chosen-range"),
                );
                ui.radio_value(
                    &mut self.policy,
                    SnapPolicy::Inside,
                    tr_ed("ed.stay-inside-shorter"),
                );
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr_ed("ed.video-encoder"));
                ui.radio_value(
                    &mut self.exact.encoder,
                    ExactEncoder::Nvenc,
                    tr_ed("ed.nvidia-hardware"),
                );
                ui.radio_value(
                    &mut self.exact.encoder,
                    ExactEncoder::MediaFoundation,
                    "Media Foundation",
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(tr_ed("ed.quality-lower-better"));
                ui.add(egui::Slider::new(&mut self.exact.quality, 12..=32));
            });
        }
        if ui
            .add_enabled(
                !self.ed.doc().is_empty(),
                crate::theme::primary_button(tr_ed("ed.cut-and-save")),
            )
            .on_hover_text(tr_ed("ed.first-shows-exactly-what"))
            .clicked()
        {
            self.prepare_save();
        }
        for b in &self.blockers {
            ui.colored_label(WARN, b);
        }
        if let Some((ok, lines)) = &self.result {
            let col = if *ok { crate::theme::SUCCESS } else { WARN };
            for l in lines {
                ui.colored_label(col, self.user_track_names(l));
            }
        }
        // the files that were published and verified: open exactly those (never a predicted name)
        if !self.published.is_empty() && self.save.is_none() {
            ui.horizontal_wrapped(|ui| {
                for p in self.published.clone() {
                    let name = p.file_name().map_or_else(
                        || p.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    if ui
                        .button(trf_ed("ed.open-result", &[&name]))
                        .on_hover_text(trf_ed("ed.opens-in-the-player", &[&p.display()]))
                        .clicked()
                    {
                        self.open_result = Some((p, self.save_codec.clone()));
                    }
                }
            });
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
                Err(bl) => {
                    self.blockers = bl.iter().map(|b| blocker_text_in(b, msg_lang())).collect()
                }
                Ok(plan) => {
                    let names =
                        output_names(self.base_name.trim(), &ext, doc.mode(), plan.files.len());
                    let text = plan_text_in(&plan, msg_lang());
                    self.confirm = Some(Confirm {
                        plan: ConfirmPlan::Fast(plan),
                        text,
                        names,
                        doc: self.ed.doc().clone(),
                    });
                }
            },
            SaveKind::Export => self.prepare_export(&ext),
            SaveKind::Exact => {
                let prep = &self.opened.prepared;
                match plan_exact_save(doc, &prep.facts.video, &prep.track_ids()) {
                    Err(bl) => {
                        self.blockers = bl
                            .iter()
                            .map(|b| exact_blocker_text_in(b, msg_lang()))
                            .collect()
                    }
                    Ok(plan) => match planned_format(prep, &plan, &self.exact) {
                        Err(u) => self.blockers = vec![u.text(msg_lang())],
                        Ok(fmt) => {
                            let names = output_names(
                                self.base_name.trim(),
                                &ext,
                                doc.mode(),
                                plan.files.len(),
                            );
                            let text = exact_plan_text_in(&plan, &fmt, &self.exact, msg_lang());
                            self.confirm = Some(Confirm {
                                plan: ConfirmPlan::Exact(Box::new(plan)),
                                text,
                                names,
                                doc: self.ed.doc().clone(),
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
            self.blockers = vec![tr_ed("ed.the-source-file-s")];
            return;
        };
        let plan = match plan_exact_save(doc, &prep.facts.video, &prep.track_ids()) {
            Ok(p) => p,
            Err(bl) => {
                self.blockers = bl
                    .iter()
                    .map(|b| exact_blocker_text_in(b, msg_lang()))
                    .collect();
                return;
            }
        };
        let files: Vec<FileInput> = editor::export::file_inputs(&plan);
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
        let ex = match export_core::plan::build_in(
            &request,
            &source,
            self.export.caps(),
            &files,
            &tracks,
            export_core::budget::OverheadModel::PROPOSAL,
            msg_lang(),
        ) {
            Ok(p) => p,
            Err(e) => {
                self.blockers = vec![e.text(msg_lang())];
                return;
            }
        };
        if editor::export::trace_dir().is_some() {
            // Task 017-R diagnostics: the exact request of the window, replayable by `mf-edittool export --args-file`
            let out = if self.export_dir.trim().is_empty() {
                self.clip
                    .path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_default()
            } else {
                PathBuf::from(self.export_dir.trim())
            };
            editor::export::write_trace(
                "replay-args.txt",
                &editor::export::replay_args_text(
                    self.ffmpeg.as_deref().unwrap_or(Path::new("")),
                    &self.clip.path,
                    doc,
                    &ex.request,
                    &out,
                ),
            );
        }
        let ext = if ex.request.container.extension().is_empty() {
            ext_fallback
        } else {
            ex.request.container.extension()
        };
        let names = output_names(self.base_name.trim(), ext, doc.mode(), plan.files.len());
        let lines: Vec<String> = ex
            .summary_rows_in(source.video.fps, msg_lang())
            .into_iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect();
        self.confirm = Some(Confirm {
            doc: self.ed.doc().clone(),
            plan: ConfirmPlan::Export(Box::new((plan, ex))),
            text: PlanText {
                exact: true,
                title: tr_ed("ed.export-this-is-exactly"),
                lines,
            },
            names,
        });
    }

    /// The folder the files of `plan` go to: the typed export folder, or the source file's folder.
    fn target_dir(&self, plan: &ConfirmPlan) -> Option<PathBuf> {
        if matches!(plan, ConfirmPlan::Export(_)) && !self.export_dir.trim().is_empty() {
            Some(PathBuf::from(self.export_dir.trim()))
        } else {
            self.clip.path.parent().map(Path::to_path_buf)
        }
    }

    fn start_save(&mut self, ctx: &egui::Context, c: Confirm, ffmpeg: Option<PathBuf>) {
        let out_dir = self.target_dir(&c.plan);
        self.start_save_in(ctx, c, ffmpeg, out_dir);
    }

    fn start_save_in(
        &mut self,
        ctx: &egui::Context,
        c: Confirm,
        ffmpeg: Option<PathBuf>,
        out_dir: Option<PathBuf>,
    ) {
        let Some(dir) = ffmpeg else {
            self.result = Some((false, vec![tr_ed("ed.ffmpeg-is-not-configured")]));
            return;
        };
        let Some(out_dir) = out_dir else {
            self.result = Some((false, vec![tr_ed("ed.the-destination-folder-cannot")]));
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
        let save_doc = c.doc.clone();
        let save_codec = match &c.plan {
            ConfirmPlan::Fast(_) => self.clip.codec.clone(),
            ConfirmPlan::Exact(_) => Some("h264".to_string()),
            ConfirmPlan::Export(b) => Some(
                match b.1.request.video_codec {
                    export_core::request::VideoCodec::H264 => "h264",
                    export_core::request::VideoCodec::Hevc => "hevc",
                    export_core::request::VideoCodec::Av1 => "av1",
                }
                .to_string(),
            ),
        };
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
                            match helper_path()
                                .ok_or_else(|| tr_ed("ed.mf-mediahelper-exe-was"))
                                .and_then(|h| {
                                    std::fs::canonicalize(&dir)
                                        .map_err(|e| trf_ed("ed.ffmpeg-folder", &[&e]))
                                        .and_then(|d| Isolation::new_verified(&h, d))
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
                                            } => trf_ed(
                                                "ed.file-encoding-attempt-of",
                                                &[
                                                    &(file + 1),
                                                    &attempt,
                                                    &of,
                                                    &video_kbps.map_or(String::new(), |k| {
                                                        format!(", bitrate obrazu {k} kbit/s")
                                                    }),
                                                ],
                                            ),
                                            ExportStatus::Measured {
                                                file,
                                                attempt,
                                                bytes,
                                                limit,
                                            } => trf_ed(
                                                "ed.file-attempt-measured-bytes",
                                                &[
                                                    &(file + 1),
                                                    &attempt,
                                                    &bytes,
                                                    &limit.map_or(String::new(), |l| {
                                                        format!(" (limit {l})")
                                                    }),
                                                ],
                                            ),
                                            ExportStatus::Validating { file, permille } => trf_ed(
                                                "ed.file-checking",
                                                &[&(file + 1), &(permille / 10)],
                                            ),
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
                self.save_doc = Some(save_doc);
                self.save_codec = save_codec;
                self.save = Some(SaveRun {
                    rx,
                    progress,
                    status,
                    cancel,
                    started: Instant::now(),
                })
            }
            Err(e) => self.result = Some((false, vec![trf_ed("ed.the-save-could-not", &[&e])])),
        }
    }

    /// Collects the result of a finished save; returns the folder to rescan when files were published.
    /// Collects the running save; when it belonged to a queued export the queue entry is closed, and the next waiting export starts.
    fn poll_save(&mut self) -> Option<PathBuf> {
        let cancelled = self.save.as_ref().is_some_and(|r| r.cancel.is_cancelled());
        let out = self.poll_save_inner();
        if self.save.is_none() {
            if let Some(id) = self.queue_active.take() {
                let (ok, first) = self
                    .result
                    .as_ref()
                    .map_or((false, String::new()), |(ok, l)| {
                        (*ok, l.first().cloned().unwrap_or_default())
                    });
                self.queue
                    .finish(id, if ok { Ok(()) } else { Err(first) }, cancelled);
            }
            self.pump_queue();
        }
        out
    }

    /// Starts the next waiting export when nothing runs. The source is validated right before it starts (a file that vanished or changed fails the job; no
    /// temporary file exists for it).
    fn pump_queue(&mut self) {
        if self.save.is_some() || self.queue_closed.load(Ordering::Relaxed) {
            return;
        }
        let Some(ctx) = self.ctx_hint.clone() else {
            return;
        };
        let Some(i) = self
            .queue
            .start_next(|q| match std::fs::metadata(&q.source) {
                Ok(m) if m.len() == q.source_len => Ok(()),
                Ok(_) => Err(tr_ed("ed.the-source-file-changed")),
                Err(e) => Err(trf_ed("ed.the-source-file-is", &[&e])),
            })
        else {
            return;
        };
        let (id, label, plan, names, out_dir, doc) = {
            let j = &self.queue.jobs()[i];
            (
                j.id,
                j.label.clone(),
                j.payload.plan.clone(),
                j.payload.names.clone(),
                j.payload.out_dir.clone(),
                j.payload.doc.clone(),
            )
        };
        let (text, ffmpeg) = (
            PlanText {
                exact: true,
                title: label,
                lines: Vec::new(),
            },
            self.ffmpeg.clone(),
        );
        self.queue_active = Some(id);
        self.start_save_in(
            &ctx,
            Confirm {
                plan: ConfirmPlan::Export(plan),
                text,
                names,
                doc,
            },
            ffmpeg,
            Some(out_dir),
        );
        if self.save.is_none() {
            // it could not start (no FFmpeg, no folder): the reason is in `result`
            self.queue_active = None;
            let why = self
                .result
                .as_ref()
                .and_then(|(_, l)| l.first().cloned())
                .unwrap_or_default();
            self.queue.finish(id, Err(why), false);
            self.pump_queue();
        }
    }

    /// Puts the confirmed export at the end of the queue.
    fn enqueue_export(&mut self, c: Confirm) {
        let out_dir = self.target_dir(&c.plan);
        let ConfirmPlan::Export(plan) = c.plan else {
            return;
        };
        let Some(out_dir) = out_dir else {
            self.result = Some((false, vec![tr_ed("ed.the-destination-folder-cannot")]));
            return;
        };
        let label = format!(
            "{} → {}",
            self.clip
                .path
                .file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into_owned()),
            c.names.join(", ")
        );
        let job = QueuedExport {
            doc: c.doc,
            plan,
            names: c.names,
            out_dir,
            source: self.clip.path.clone(),
            source_len: std::fs::metadata(&self.clip.path).map_or(0, |m| m.len()),
        };
        match self.queue.push(label, job) {
            Ok(_) => self.result = Some((true, vec![tr_ed("ed.added-to-the-export")])),
            Err(_) => {
                self.result = Some((
                    false,
                    vec![trf_ed(
                        "ed.the-queue-is-full",
                        &[&export_core::queue::MAX_JOBS],
                    )],
                ))
            }
        }
        self.pump_queue();
    }

    fn queue_ui(&mut self, ui: &mut egui::Ui) {
        if self.queue.jobs().is_empty() {
            return;
        }
        ui.separator();
        ui.strong(trf_ed(
            "ed.export-queue-open-at",
            &[&self.queue.open_count(), &export_core::queue::MAX_JOBS],
        ));
        let mut cancel: Option<u64> = None;
        for j in self.queue.jobs() {
            ui.horizontal_wrapped(|ui| {
                let col = match &j.status {
                    JobStatus::Done => crate::theme::SUCCESS,
                    JobStatus::Failed(_) => WARN,
                    _ => GREY,
                };
                ui.colored_label(col, format!("[{}]", j.status.label_in(msg_lang())));
                ui.label(&j.label);
                if let JobStatus::Failed(why) = &j.status {
                    ui.colored_label(WARN, why);
                }
                let stop = if matches!(j.status, JobStatus::Pending) {
                    &tr_ed("ed.remove-from-queue")
                } else {
                    &tr_ed("ed.cancel-export")
                };
                if j.status.is_open() && ui.small_button(format!("{stop}: {}", j.label)).clicked() {
                    cancel = Some(j.id);
                }
            });
        }
        if let Some(id) = cancel {
            match self.queue.cancel(id) {
                CancelOutcome::StopActive => {
                    if let Some(run) = &self.save {
                        run.cancel.cancel();
                    }
                }
                CancelOutcome::Removed | CancelOutcome::Nothing => {}
            }
        }
        if ui.small_button(tr_ed("ed.clear-finished")).clicked() {
            self.queue.clear_finished();
        }
    }

    fn poll_save_inner(&mut self) -> Option<PathBuf> {
        let run = self.save.as_ref()?;
        let rep = match run.rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                self.save = None;
                self.result = Some((false, vec![tr_ed("ed.the-save-ended-unexpectedly")]));
                return None;
            }
        };
        let secs = run.started.elapsed().as_secs_f32();
        self.save = None;
        let saved_doc = self.save_doc.take();
        self.published.clear();
        let mut lines = Vec::new();
        let rep = match *rep {
            Done::Fast(r) => r,
            Done::Exact(Err(e)) => {
                self.result = Some((false, vec![trf_ed("ed.the-exact-save-failed", &[&e])]));
                return None;
            }
            Done::Export(Err(e)) => {
                self.result = Some((false, vec![trf_ed("ed.the-export-failed", &[&e])]));
                return None;
            }
            Done::Export(Ok(r)) => {
                let ok = r.outcome.error.is_none();
                match &r.outcome.error {
                    Some(e) => lines.push(match &r.gave_up {
                        Some((_, g)) => {
                            trf_ed("ed.nothing-was-published", &[&g.explain_in(msg_lang())])
                        }
                        None => save_error_text_in(e, msg_lang()),
                    }),
                    None => lines.push(trf_ed(
                        "ed.exported-in-s-the",
                        &[&files_phrase(r.files.len()), &format!("{:.1}", secs)],
                    )),
                }
                for t in &r.attempts {
                    lines.push(trf_ed(
                        "ed.attempt-bytes",
                        &[
                            &(t.file + 1),
                            &t.attempt,
                            &t.bytes,
                            &t.video_payload,
                            &t.audio_payload,
                            &t.container_overhead,
                            &t.video_kbps.map_or(String::new(), |k| {
                                trf_ed("ed.video-bitrate-kbit-s", &[&k])
                            }),
                        ],
                    ));
                }
                for (path, c) in &r.files {
                    lines.push(trf_ed(
                        "ed.bytes-mib-frames-after",
                        &[
                            &path.display(),
                            &c.bytes,
                            &format!("{:.2}", c.bytes as f64 / 1_048_576.0),
                            &c.size.0,
                            &c.size.1,
                            &c.video_frames,
                        ],
                    ));
                }
                self.result = Some((ok, lines));
                self.published = r.files.iter().map(|(p, _)| p.clone()).collect();
                if ok && let Some(d) = saved_doc {
                    self.baseline = d;
                }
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
                    Some(e) => lines.push(save_error_text_in(e, msg_lang())),
                    None => lines.push(trf_ed(
                        "ed.saved-in-s-the",
                        &[&files_phrase(r.files.len()), &format!("{:.1}", secs)],
                    )),
                }
                for f in &r.files {
                    lines.push(trf_ed(
                        "ed.mib-frames-video-encoder",
                        &[
                            &f.path.display(),
                            &(f.check.bytes / (1 << 20)),
                            &f.check.video_frames,
                            &format_time(f.check.video_duration),
                            &f.run.encoder,
                            &format!("{:.1}", f.run.seconds),
                        ],
                    ));
                }
                self.result = Some((ok, lines));
                self.published = r.files.iter().map(|f| f.path.clone()).collect();
                if ok && let Some(d) = saved_doc {
                    self.baseline = d;
                }
                return (!r.outcome.published.is_empty())
                    .then(|| self.clip.path.parent().map(Path::to_path_buf))
                    .flatten();
            }
        };
        let ok = rep.outcome.error.is_none();
        match &rep.outcome.error {
            Some(e) => lines.push(save_error_text_in(e, msg_lang())),
            None => lines.push(trf_ed(
                "ed.saved-in-s-the",
                &[&files_phrase(rep.files.len()), &format!("{:.1}", secs)],
            )),
        }
        for f in &rep.files {
            lines.push(trf_ed(
                "ed.mib-video-video-packets",
                &[
                    &f.path.display(),
                    &(f.verify.bytes / (1 << 20)),
                    &format_time(f.verify.video_duration),
                    &f.verify.packets.first().copied().unwrap_or(0),
                ],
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
            lines.push(trf_ed(
                "ed.metadata-carried-over-skipped",
                &[
                    &join_or_none(&moved),
                    &join_or_none(&omitted),
                    &m.recomputed.join(", "),
                ],
            ));
        }
        self.result = Some((ok, lines));
        self.published = rep.files.iter().map(|f| f.path.clone()).collect();
        if ok && let Some(d) = saved_doc {
            self.baseline = d;
        }
        (!rep.outcome.published.is_empty())
            .then(|| self.clip.path.parent().map(Path::to_path_buf))
            .flatten()
    }

    /// The texts of the editor crate name an audio track by its container id (`track:2`); the person sees the position (`ścieżka 2`), the same as in the
    /// tabs. The id stays in the expandable technical details of the track.
    fn user_track_names(&self, text: &str) -> String {
        let ids: Vec<&str> = self
            .ed
            .doc()
            .tracks()
            .iter()
            .map(|t| t.id.as_str())
            .collect();
        name_tracks_by_position(&ids, text, msg_lang())
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.confirm else { return };
        let (title, lines, names, exact) = (
            c.text.title.clone(),
            c.text
                .lines
                .iter()
                .map(|l| self.user_track_names(l))
                .collect::<Vec<_>>(),
            c.names.clone(),
            c.text.exact,
        );
        let is_export = matches!(c.plan, ConfirmPlan::Export(_));
        // from the document the plan was made of, so a later change of the listening volume cannot change what is shown here
        let audio = match &c.plan {
            ConfirmPlan::Export(b) => b.1.request.audio_mode,
            _ => export_core::request::AudioMode::Separate,
        };
        let (effects, reencode) = (
            track_effects(c.doc.tracks(), audio),
            audio != export_core::request::AudioMode::None
                && c.doc.tracks().iter().any(bakes_a_level),
        );
        let saving = self.save.is_some();
        let save_label = if !exact {
            tr_ed("ed.save-despite-the-differences")
        } else if is_export && saving {
            tr_ed("ed.add-to-queue-another")
        } else {
            tr_ed("ed.save-2")
        };
        let text = ConfirmView {
            title: &title,
            exact,
            lines: &lines,
            effects: &effects,
            reencode,
            names: &names,
            save_label: &save_label,
            offer_queue: is_export && !saving,
        };
        let action = confirm_window(ctx, &text).0; // 1 = save, 2 = cancel, 3 = queue
        match action {
            1 => {
                if let Some(c) = self.confirm.take() {
                    if saving {
                        // only an export is ever confirmed while another save runs: it waits in the queue
                        self.enqueue_export(c);
                    } else {
                        let dir = self.ffmpeg.clone();
                        self.start_save(ctx, c, dir);
                    }
                }
            }
            3 => {
                if let Some(c) = self.confirm.take() {
                    self.enqueue_export(c);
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
mod track_effect_tests {
    use super::{MsgLang, bakes_a_level, name_tracks_by_position, track_effects};
    use edit_core::edl::TrackSetting;
    use export_core::request::AudioMode;

    fn track(gain: f32, include: bool, bake: bool) -> TrackSetting {
        TrackSetting {
            id: "track:1".into(),
            preview_muted: true,
            preview_gain: gain,
            include_in_output: include,
            bake_gain: bake,
        }
    }

    #[test]
    fn the_texts_name_a_track_by_its_position_never_by_the_container_id() {
        assert_eq!(
            name_tracks_by_position(
                &["track:2", "track:3", "track:4"],
                "Ścieżki audio: track:2 160 kbit/s, wzmocnienie ×0.50; track:3 160 kbit/s",
                MsgLang::Pl
            ),
            "Ścieżki audio: ścieżka 1 160 kbit/s, wzmocnienie ×0.50; ścieżka 2 160 kbit/s"
        );
        assert_eq!(
            name_tracks_by_position(&["track:2"], "ścieżka track:2: brak", MsgLang::Pl),
            "ścieżka 1: brak"
        );
        // the line about a permanent level starts with a capital; English texts name the position in English
        assert_eq!(
            name_tracks_by_position(&["track:2"], "Ścieżka track:2: głośność ×0.50", MsgLang::Pl),
            "Ścieżka 1: głośność ×0.50"
        );
        assert_eq!(
            name_tracks_by_position(
                &["track:2", "track:3"],
                "Track track:2: volume ×0.50; there is no packet on track track:3 here; track:3 160 kbit/s",
                MsgLang::En
            ),
            "Track 1: volume ×0.50; there is no packet on track 2 here; track 2 160 kbit/s"
        );
    }

    #[test]
    fn a_file_without_sound_or_with_one_mix_is_never_described_as_separate_tracks() {
        localization::set_current(localization::Lang::PL);
        let t = [track(0.5, true, true), track(1.0, true, false)];
        assert_eq!(
            track_effects(&t, AudioMode::None),
            ["Plik bez dźwięku: żadna ścieżka do niego nie trafi."]
        );
        assert_eq!(
            track_effects(&t, AudioMode::Mix),
            [
                "Ścieżka 1 · w jednym miksie, 50% na stałe",
                "Ścieżka 2 · w jednym miksie, bez zmiany",
            ]
        );
    }

    #[test]
    fn only_a_written_level_is_announced_as_permanent() {
        localization::set_current(localization::Lang::PL);
        let t = [
            track(0.5, true, true),
            track(0.5, true, false),
            track(1.0, true, true),
            track(0.5, false, true),
        ];
        assert_eq!(
            track_effects(&t, AudioMode::Separate),
            [
                "Ścieżka 1 · 50% na stałe",
                "Ścieżka 2 · bez zmiany",
                "Ścieżka 3 · bez zmiany",
                "Ścieżka 4 · nie trafi do pliku",
            ]
        );
        assert_eq!(
            t.iter().map(bakes_a_level).collect::<Vec<_>>(),
            [true, false, false, false]
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 057F: in the 1000 x 640 window at 150 % the tool column is 260 points. A card wider than the column moves the edge of the panel
    /// (egui keeps the panel at its largest width and lets the neighbour take the rest), and the picture was drawn over the column.
    #[test]
    fn the_listening_controls_stay_inside_a_narrow_tool_column() {
        let ctx = egui::Context::default();
        crate::app::setup_fonts(&ctx);
        crate::theme::apply(&ctx);
        let screen = Vec2::new(1000.0 / 1.5, 640.0 / 1.5);
        for width in [260.0_f32, 342.0] {
            let (mut muted, mut solo, mut gain) = (false, false, 1.0_f32);
            let mut left = 0.0;
            for n in 0..3 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
                    time: Some(f64::from(n) * 0.016),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(raw, |ui| {
                    let panel = egui::Panel::right(("column", width as u32))
                        .resizable(false)
                        .exact_size(width)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    egui::Frame::group(ui.style()).show(ui, |ui| {
                                        listen_controls(ui, &mut muted, &mut solo, &mut gain);
                                    });
                                });
                        });
                    left = panel.response.rect.left();
                });
                output.textures_delta.clear();
            }
            assert!(
                (left - (screen.x - width)).abs() < 1.5,
                "column {width}: the panel starts at {left}, expected {}",
                screen.x - width
            );
        }
    }

    /// 057F: with several files the confirmation was taller than the 1000 x 640 window at 150 %, and Save / Cancel were below it.
    #[test]
    fn the_buttons_of_the_confirmation_stay_on_a_small_screen() {
        let ctx = egui::Context::default();
        crate::app::setup_fonts(&ctx);
        crate::theme::apply(&ctx);
        let screen = Vec2::new(1000.0 / 1.5, 640.0 / 1.5);
        let lines: Vec<String> = (0..12).map(|i| format!("line {i} of the plan")).collect();
        let effects: Vec<String> = (1..4).map(|i| format!("Track {i}: unchanged")).collect();
        let names: Vec<String> = (0..16).map(|i| format!("clip-{i:02}.mp4")).collect();
        let view = ConfirmView {
            title: "exactly this will be saved",
            exact: true,
            lines: &lines,
            effects: &effects,
            reencode: true,
            names: &names,
            save_label: "Save",
            offer_queue: true,
        };
        let mut cancel = Rect::NOTHING;
        for n in 0..6 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
                time: Some(f64::from(n) * 0.1),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| cancel = confirm_window(ui.ctx(), &view).1);
            output.textures_delta.clear();
        }
        assert!(
            Rect::from_min_size(Pos2::ZERO, screen).contains_rect(cancel),
            "Cancel is outside the screen: {cancel:?}"
        );
    }

    /// 057F: the overall volume and mute stayed with the player only, while the editor had them next to the tracks before.
    #[test]
    fn the_overall_mute_is_in_the_listening_column() {
        let ctx = egui::Context::default();
        crate::app::setup_fonts(&ctx);
        crate::theme::apply(&ctx);
        let mut master = (1.0_f32, false);
        let (mut mute_at, mut changed) = (Pos2::ZERO, false);
        for n in 0..6 {
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(260.0, 300.0))),
                time: Some(f64::from(n) * 0.05),
                ..Default::default()
            };
            raw.events = match n {
                2 => vec![egui::Event::PointerMoved(mute_at)],
                3 => vec![press_event(mute_at)],
                4 => vec![egui::Event::PointerButton {
                    pos: mute_at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                _ => Vec::new(),
            };
            let mut output = ctx.run_ui(raw, |ui| {
                let (c, level, mute) = master_controls(ui, &mut master);
                changed |= c;
                mute_at = mute.rect.center();
                assert!(level.rect.right() <= 260.0 && mute.rect.right() <= 260.0);
            });
            output.textures_delta.clear();
        }
        assert!(changed && master.1, "the click muted: {master:?}");
    }

    fn press_event(pos: Pos2) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// L-136 / Task 018 S6 (historical failure): a drag on an 800 px timeline of a 302.059 s clip, button pressed 4 px from the left edge. egui recognises
    /// the drag only after the pointer has moved past the click distance, so the position it reports at that moment (`interact_pointer_pos`) is several
    /// pixels = seconds after the press. The origin the editor uses must be the PRESS, not that position.
    #[test]
    fn a_new_range_starts_where_the_button_went_down_not_where_the_drag_was_recognised() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::new(100.0, 40.0), Vec2::new(800.0, 78.0));
        let press = Pos2::new(rect.min.x + 4.0, 80.0);
        let at = |dx: f32| Pos2::new(press.x + dx, press.y);
        let frames: Vec<Vec<egui::Event>> = vec![
            vec![egui::Event::PointerMoved(press)], // the widget must exist in the previous frame to be hit
            vec![egui::Event::PointerMoved(press)],
            vec![press_event(press)],
            vec![egui::Event::PointerMoved(at(3.0))],
            vec![egui::Event::PointerMoved(at(9.0))],
            vec![egui::Event::PointerMoved(at(15.0))],
            vec![egui::Event::PointerMoved(at(40.0))],
        ];
        let mut remembered: Option<Pos2> = None;
        let mut recognised: Option<(Pos2, Option<Pos2>)> = None; // (position egui reports, origin the editor uses)
        for (n, events) in frames.into_iter().enumerate() {
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 300.0))),
                time: Some(n as f64 * 0.016),
                ..Default::default()
            };
            raw.events = events;
            let mut output = ctx.run_ui(raw, |ui| {
                let resp = ui.interact(rect, egui::Id::unique("timeline"), Sense::click_and_drag());
                if let Some(p) = ui.input(|i| last_primary_press(&i.events)) {
                    remembered = Some(p);
                }
                if resp.drag_started() && recognised.is_none() {
                    let reported = resp
                        .interact_pointer_pos()
                        .expect("a position while dragging");
                    let origin = drag_origin(
                        remembered,
                        ui.input(|i| i.pointer.press_origin()),
                        Some(reported),
                    );
                    recognised = Some((reported, origin));
                }
            });
            output.textures_delta.clear(); // the test never paints
        }
        let (reported, origin) = recognised.expect("egui recognised the drag");
        let secs_per_px = 302.059 / 800.0;
        // the cause: at recognition the pointer is already past the press (>= 2 s later on this clip)
        assert!(
            f64::from(reported.x - press.x) * secs_per_px >= 2.0,
            "recognition at +{} px is not late enough to reproduce S6",
            reported.x - press.x
        );
        // the fix: the selection starts at the press, within a single pixel (0.38 s) of the intent
        let origin = origin.expect("an origin");
        assert!(
            (origin.x - press.x).abs() < 0.5,
            "origin {origin:?} vs press {press:?}"
        );
        // and the historical behaviour (the reported position) would have started the selection >= 2 s late
        assert!(f64::from(reported.x - origin.x) * secs_per_px >= 2.0);
    }

    #[test]
    fn the_press_is_found_in_a_single_frame_with_press_move_and_release_and_the_fallbacks_hold() {
        let p = Pos2::new(10.0, 20.0);
        let q = Pos2::new(60.0, 20.0);
        let release = egui::Event::PointerButton {
            pos: q,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        };
        let secondary = egui::Event::PointerButton {
            pos: Pos2::new(1.0, 1.0),
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        // a fast press-move-release inside ONE frame still yields the press, not the release or the right button
        let events = [
            egui::Event::PointerMoved(p),
            press_event(p),
            secondary,
            egui::Event::PointerMoved(q),
            release,
        ];
        assert_eq!(last_primary_press(&events), Some(p));
        assert_eq!(last_primary_press(&[egui::Event::PointerMoved(q)]), None);
        // priority: the remembered press, then egui's press origin, then the reported position
        assert_eq!(drag_origin(Some(p), Some(q), Some(q)), Some(p));
        assert_eq!(drag_origin(None, Some(p), Some(q)), Some(p));
        assert_eq!(drag_origin(None, None, Some(q)), Some(q));
        assert_eq!(drag_origin(None, None, None), None);
    }

    #[test]
    fn the_view_never_leaves_the_clip_and_zoom_keeps_the_anchor() {
        // zero origin
        let v = zoom_view((0.0, 100.0), 0.0, 100.0, 0.5, 50.0);
        assert!((v.1 - 50.0).abs() < 1e-9);
        assert!((v.0 - 25.0).abs() < 1e-9, "the anchor stays in the middle");
        // zoom out past the whole clip stops at the clip
        assert_eq!(zoom_view(v, 0.0, 100.0, 8.0, 50.0), (0.0, 100.0));
        // very deep zoom stops at the minimum span
        let mut z = (0.0, 100.0);
        for _ in 0..40 {
            z = zoom_view(z, 0.0, 100.0, 0.5, 10.0);
        }
        assert!((z.1 - MIN_SPAN_SECS).abs() < 1e-9);
        assert!(z.0 >= 0.0 && z.0 + z.1 <= 100.0 + 1e-9);
        // a clip shorter than the minimum span: the window is the whole clip
        assert_eq!(zoom_view((0.0, 0.2), 0.0, 0.2, 0.5, 0.1), (0.0, 0.2));
    }

    #[test]
    fn a_new_range_drag_is_ordered_clamped_to_the_free_gap_and_ignores_tiny_drags() {
        let t = Time::from_secs;
        // dragged to the left: ordered
        assert_eq!(
            new_range_bounds(t(20), t(10), t(0), t(100)),
            Some((t(10), t(20)))
        );
        // never crosses a neighbour (the gap is 30..50)
        assert_eq!(
            new_range_bounds(t(35), t(90), t(30), t(50)),
            Some((t(35), t(50)))
        );
        assert_eq!(
            new_range_bounds(t(35), t(1), t(30), t(50)),
            Some((t(30), t(35)))
        );
        // a click or a 10 ms drag adds nothing
        assert_eq!(new_range_bounds(t(5), t(5), t(0), t(100)), None);
        assert_eq!(
            new_range_bounds(
                t(5),
                t(5).checked_add(Time::from_hns(100_000)).unwrap(),
                t(0),
                t(100)
            ),
            None
        );
        // exactly the minimum is accepted
        assert!(
            new_range_bounds(
                t(5),
                t(5).checked_add(min_new_range()).unwrap(),
                t(0),
                t(100)
            )
            .is_some()
        );
    }

    #[test]
    fn solo_silences_every_other_track_in_the_preview_only() {
        assert!(!preview_silent(false, None, 0));
        assert!(preview_silent(true, None, 0));
        assert!(
            !preview_silent(false, Some(1), 1),
            "the soloed track is heard"
        );
        assert!(preview_silent(false, Some(1), 0), "the others are not");
        assert!(
            preview_silent(true, Some(1), 1),
            "a muted track stays muted even when soloed"
        );
    }

    #[test]
    fn a_non_zero_origin_and_the_end_of_the_clip_are_respected() {
        // clip begins at 10 s and lasts 60 s
        assert_eq!(fit_view(10.0, 60.0), (10.0, 60.0));
        let p = pan_view((10.0, 20.0), 10.0, 60.0, -50.0);
        assert_eq!(p, (10.0, 20.0), "cannot pan before the origin");
        let q = pan_view((10.0, 20.0), 10.0, 60.0, 500.0);
        assert_eq!(q, (50.0, 20.0), "cannot pan past the end (10 + 60 - 20)");
        // garbage in, valid window out
        let c = clamp_view((f64::NAN, f64::INFINITY), 10.0, 60.0);
        assert_eq!(c, (10.0, 60.0));
        let d = clamp_view((1000.0, 5.0), 10.0, 60.0);
        assert!((d.0 - 65.0).abs() < 1e-9 && (d.1 - 5.0).abs() < 1e-9);
    }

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

    /// Changes a track like the track controls do (any argument may be `None`).
    pub fn script_track(
        &mut self,
        index: usize,
        gain: Option<f32>,
        mute: Option<bool>,
        include: Option<bool>,
    ) -> Result<(), String> {
        let s = self.session()?;
        let id =
            s.ed.doc()
                .tracks()
                .get(index)
                .map(|t| t.id.clone())
                .ok_or("no such track")?;
        s.apply(|d| {
            if let Some(g) = gain {
                d.set_preview_gain(&id, g)?;
            }
            if let Some(m) = mute {
                d.set_preview_muted(&id, m)?;
            }
            if let Some(i) = include {
                d.set_include_in_output(&id, i)?;
            }
            Ok(())
        })
        .ok_or_else(|| s.msg.clone().unwrap_or_default())
    }

    /// The edit description as autosave would store it (default view).
    #[must_use]
    pub fn script_project_text(&self) -> Option<String> {
        match &self.stage {
            Stage::Open(s) => Some(
                edit_core::project::Project::capture(s.ed.doc(), ViewState::default()).encode(),
            ),
            _ => None,
        }
    }

    /// Writes stored by autosave so far.
    #[must_use]
    pub fn script_autosave_writes(&self) -> u64 {
        self.autosave.as_ref().map_or(0, |a| a.stats().writes)
    }

    /// Discards a stored edit exactly as the "Odrzuć" button of the recovery list does.
    pub fn script_discard_stored(&mut self, identity: &str, path: &Path) {
        if let Some(a) = &self.autosave {
            a.discard(identity, path);
        }
        self.recovery.forget(identity);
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

/// "1 plik", "2 pliki", "5 plików" (Polish plural forms).
fn files_phrase(n: usize) -> String {
    let form = match (n % 10, n % 100) {
        (1, _) if n == 1 => "plik",
        (2..=4, 12..=14) => "plików",
        (2..=4, _) => "pliki",
        _ => "plików",
    };
    format!("{n} {form}")
}

#[cfg(test)]
mod phrase_tests {
    use super::files_phrase;

    #[test]
    fn polish_plural_of_files() {
        assert_eq!(files_phrase(1), "1 plik");
        assert_eq!(files_phrase(2), "2 pliki");
        assert_eq!(files_phrase(4), "4 pliki");
        assert_eq!(files_phrase(5), "5 plików");
        assert_eq!(files_phrase(12), "12 plików");
        assert_eq!(files_phrase(22), "22 pliki");
        assert_eq!(files_phrase(0), "0 plików");
    }
}
