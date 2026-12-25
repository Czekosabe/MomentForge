//! The library window: state, drawing, paging of query results, thumbnails and the built-in scripted benchmark (Phase 02-A).

use crate::org_ui::{Act, OrgSettings, OrgUi, Preset, Source};
use crate::thumbgen::MfThumbGenerator;
use crate::video::{self, Cmd as VCmd, Video};
use crate::views_ui::ViewsUi;
use crate::{Args, MAIN_START, VRAM_DEDICATED, VRAM_SHARED};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Vec2};
use library::query::{ClipQuery, ClipRow, FolderScope, GameFilter, GroupBy, RuleFilter, SortKey};
use library::service::{Cmd, LibraryService, QueryRequest, QueryResponse, QueryService, Wakeup};
use library::thumbs::{ThumbCache, ThumbConfig, ThumbService, ThumbWant, thumb_key};
use library::views::ViewSpec;
use library::{ClipState, FolderInfo, Library, ScanOptions};
use localization::{Msg, t};
use media_core::model::MetaState;
use mf_harness::json::Json;
use playback_poc::sysinfo;
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Rows per page of query results.
const PAGE: i64 = 128;
/// Pages kept in memory (bounded: 24 x 128 rows).
const MAX_PAGES: usize = 24;
/// Cards (057): about 320 points wide in a large window (three in a row at 1360 points), about 210 in a small one; the picture is 16:9.
const CARD_IDEAL_W: f32 = 320.0;
const CARD_IDEAL_W_SMALL: f32 = 210.0;
/// Space between cards.
const CARD_GAP: f32 = 16.0;
/// Height of the text block under the picture of a card (title, details, state).
const CARD_TEXT_H: f32 = 64.0;
/// Width under which the small-window layout is used (points).
pub(crate) const SMALL_WINDOW_W: f32 = 900.0;
const ROW_H: f32 = 70.0;
/// Height of a group header in the grouped list.
const GROUP_H: f32 = 30.0;
const TILE: (u32, u32) = (library::thumbs::THUMB_W, library::thumbs::THUMB_H);
/// Bytes of one thumbnail as an RGBA texture.
const TILE_BYTES: usize = (library::thumbs::THUMB_W * library::thumbs::THUMB_H * 4) as usize;
pub(crate) const PREVIEW_MAX: (u32, u32) = (960, 540);
const GREY: Color32 = crate::theme::TEXT_DIM;

// ---- helpers ---------------------------------------------------------------------------------------------------------------------------------

/// `YYYY-MM-DD HH:MM` (UTC) from Unix milliseconds.
#[must_use]
pub fn date_text(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// `m:ss` / `h:mm:ss`.
#[must_use]
pub fn dur_text(ms: Option<i64>) -> String {
    let Some(ms) = ms else { return "—".into() };
    let s = (ms.max(0) + 500) / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Player clock with tenths of a second: `m:ss.t` / `h:mm:ss.t` (floor, never rounds up past the clip end).
#[must_use]
pub fn clock_text(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).floor() as i64;
    let s = tenths / 10;
    let t = tenths % 10;
    if s >= 3600 {
        format!("{}:{:02}:{:02}.{t}", s / 3600, s % 3600 / 60, s % 60)
    } else {
        format!("{}:{:02}.{t}", s / 60, s % 60)
    }
}

/// `123 MiB` / `1.4 GiB`.
#[must_use]
pub fn size_text(b: i64) -> String {
    // the unit follows the size: a small positive file is never shown as "0 MiB"
    let mib = b as f64 / 1_048_576.0;
    if mib >= 1024.0 {
        format!("{:.1} GiB", mib / 1024.0)
    } else if mib >= 1.0 || b <= 0 {
        format!("{mib:.0} MiB")
    } else if b >= 1024 {
        format!("{:.0} KiB", b as f64 / 1024.0)
    } else {
        format!("{b} B")
    }
}

/// The stored result of a scan ("ok: N files (...)", "cancelled") in the language of the interface; anything else is shown as it is.
#[must_use]
pub fn scan_result_text(stored: &str) -> String {
    if stored == "cancelled" {
        return t("scan.cancelled");
    }
    let n: Vec<i64> = stored
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|p| p.parse().ok())
        .collect();
    if stored.starts_with("ok:") && n.len() == 7 {
        let mut m = Msg::new("scan.done");
        for (name, v) in [
            "files",
            "new",
            "changed",
            "same",
            "damaged",
            "unsupported",
            "errors",
        ]
        .iter()
        .zip(n)
        {
            m = m.num(name, v);
        }
        return m.render();
    }
    stored.to_string()
}

/// The scan result under a folder, in a place of constant height (057I, L-379): the result comes when the scan ends, and whatever is below it (the "add
/// folder" form) must not move under the pointer. The room is that of a usual result at this width; a longer text is cut with an ellipsis and is
/// read in full in the hint and in the folder options.
fn scan_result_slot(ui: &mut egui::Ui, stored: Option<&str>) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = ui.available_width();
    let usual = scan_result_text(
        "ok: 10 files (10 new, 0 changed, 0 unchanged), 0 damaged, 0 unsupported, 0 dir errors",
    );
    let room = ui.painter().layout(usual, font.clone(), GREY, width);
    let size = Vec2::new(width, room.size().y);
    ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_min_height(size.y);
        if let Some(r) = stored {
            let text = scan_result_text(r);
            let mut job = egui::text::LayoutJob::simple(text.clone(), font, GREY, width);
            job.wrap.max_rows = room.rows.len().max(1);
            ui.add(egui::Label::new(job).show_tooltip_when_elided(false))
                .on_hover_text(text);
        }
    });
}

/// At most `n` characters (never splits a character), with an ellipsis.
#[must_use]
/// The shown name of a sort key in the interface language (LOC-1; the library crate keeps neutral English labels).
pub fn sort_name(k: SortKey) -> String {
    localization::t(match k {
        SortKey::Date => "nav.sort.date",
        SortKey::Modified => "nav.sort.modified",
        SortKey::Name => "nav.sort.name",
        SortKey::Game => "nav.sort.game",
        SortKey::Size => "nav.sort.size",
        SortKey::Duration => "nav.sort.duration",
        SortKey::Resolution => "nav.sort.resolution",
        SortKey::Fps => "nav.sort.fps",
        SortKey::Codec => "nav.sort.codec",
    })
}

pub fn clip_chars(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut t: String = s.chars().take(n.saturating_sub(1)).collect();
    t.push('…');
    t
}

fn pct(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    sorted[(((sorted.len() - 1) as f64) * p).round() as usize]
}

fn stats(v: &[f64]) -> Json {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    Json::obj([
        ("n", Json::UInt(s.len() as u64)),
        (
            "mean",
            Json::Num(if s.is_empty() {
                f64::NAN
            } else {
                s.iter().sum::<f64>() / s.len() as f64
            }),
        ),
        ("p50", Json::Num(pct(&s, 0.5))),
        ("p95", Json::Num(pct(&s, 0.95))),
        ("p99", Json::Num(pct(&s, 0.99))),
        ("max", Json::Num(s.last().copied().unwrap_or(f64::NAN))),
    ])
}

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

/// Why this clip shows a placeholder instead of a thumbnail without trying to decode it (`None` = worth decoding).
#[must_use]
pub fn placeholder_reason(r: &ClipRow) -> Option<&'static str> {
    match (r.state, r.meta_state) {
        (ClipState::Missing, _) => Some("brak pliku"),
        (ClipState::Unavailable, _) => Some("dysk niedostępny"),
        (_, MetaState::Damaged) => Some("uszkodzony"),
        (_, MetaState::Unsupported) => Some("nieobsługiwany"),
        (_, MetaState::Pending) => Some("analiza…"),
        _ => match r.video_codec.as_deref() {
            Some("h264") => None,
            Some("hevc") => Some("HEVC"),
            Some("av1") => Some("AV1"),
            Some("vp9") => Some("VP9"),
            Some(_) => Some("inny kodek"),
            None => Some("brak wideo"),
        },
    }
}

/// The words of a card in the language of the interface; the names of codecs stay as they are.
fn card_word(raw: &str) -> String {
    match raw {
        "brak pliku" => t("card.missing"),
        "dysk niedostępny" => t("card.offline"),
        "uszkodzony" => t("card.damaged"),
        "nieobsługiwany" => t("card.unsupported"),
        "analiza…" => t("card.analysing"),
        "inny kodek" => t("card.other-codec"),
        "brak wideo" => t("card.no-video"),
        "BRAK PLIKU" => t("card.badge.missing"),
        "NIEDOSTĘPNY" => t("card.badge.offline"),
        "USZKODZONY" => t("card.badge.damaged"),
        "NIEOBSŁUGIWANY" => t("card.badge.unsupported"),
        "CZĘŚCIOWE DANE" => t("card.badge.partial"),
        "W TRAKCIE ANALIZY" => t("card.badge.analysing"),
        other => other.to_string(),
    }
}

fn status_badge(r: &ClipRow) -> Option<&'static str> {
    match (r.state, r.meta_state) {
        (ClipState::Missing, _) => Some("BRAK PLIKU"),
        (ClipState::Unavailable, _) => Some("NIEDOSTĘPNY"),
        (_, MetaState::Damaged) => Some("USZKODZONY"),
        (_, MetaState::Unsupported) => Some("NIEOBSŁUGIWANY"),
        (_, MetaState::Partial) => Some("CZĘŚCIOWE DANE"),
        (_, MetaState::Pending) => Some("W TRAKCIE ANALIZY"),
        _ => None,
    }
}

// ---- memory inventory ------------------------------------------------------------------------------------------------------------------------

/// Own-process counters at one point of the run.
#[derive(Debug, Clone)]
pub struct MemPoint {
    label: &'static str,
    t_s: f64,
    private_mib: f64,
    working_set_mib: f64,
    handles: u64,
    vram_dedicated_mib: Option<f64>,
    vram_shared_mib: Option<f64>,
    /// Handles by kernel object type (only with `MF_HANDLE_CENSUS=1`).
    handle_types: std::collections::BTreeMap<String, usize>,
}

impl MemPoint {
    /// Label of the point.
    pub(crate) fn label(&self) -> &'static str {
        self.label
    }

    /// Reads the counters now.
    #[must_use]
    pub fn capture(label: &'static str) -> Self {
        let mib = |b: u64| b as f64 / 1_048_576.0;
        let ded = VRAM_DEDICATED.load(std::sync::atomic::Ordering::Relaxed);
        let sh = VRAM_SHARED.load(std::sync::atomic::Ordering::Relaxed);
        Self {
            label,
            t_s: MAIN_START.get().map_or(0.0, |t| t.elapsed().as_secs_f64()),
            private_mib: mib(sysinfo::private_bytes()),
            working_set_mib: mib(sysinfo::working_set()),
            handles: u64::from(sysinfo::handles()),
            // never sampled = no D3D11 device of ours existed; the renderer's own GPU memory is then not in these numbers
            vram_dedicated_mib: (ded + sh > 0).then(|| mib(ded)),
            vram_shared_mib: (ded + sh > 0).then(|| mib(sh)),
            handle_types: crate::handle_types(false),
        }
    }

    /// Open handles of the process at this point.
    pub(crate) fn handles(&self) -> u64 {
        self.handles
    }

    /// Private memory (MiB) at this point.
    pub(crate) fn private_mib(&self) -> f64 {
        self.private_mib
    }

    pub(crate) fn to_json(&self) -> Json {
        self.json()
    }

    fn json(&self) -> Json {
        Json::obj([
            (
                "handles_by_type",
                Json::Obj(
                    self.handle_types
                        .iter()
                        .map(|(k, v)| (k.clone(), Json::UInt(*v as u64)))
                        .collect(),
                ),
            ),
            ("label", Json::str(self.label)),
            ("t_s", Json::Num(self.t_s)),
            ("private_mib", Json::Num(self.private_mib)),
            ("working_set_mib", Json::Num(self.working_set_mib)),
            ("handles", Json::UInt(self.handles)),
            (
                "vram_dedicated_mib_last_sample",
                Json::opt(self.vram_dedicated_mib),
            ),
            (
                "vram_shared_mib_last_sample",
                Json::opt(self.vram_shared_mib),
            ),
        ])
    }
}

// ---- state -----------------------------------------------------------------------------------------------------------------------------------

struct Tex {
    handle: egui::TextureHandle,
    size: i64,
    modified: Option<i64>,
    last_used: Cell<u64>,
}

#[derive(Debug, Clone)]
enum Step {
    WaitFirstPage,
    WaitThumbsSettled,
    /// Bench: scroll so that the first clip that can have a thumbnail is on screen (the newest rows may all be placeholders).
    SeekDecodable,
    Mem(&'static str),
    Scroll(&'static str),
    Fling,
    Ops,
    RestoreView,
    Unsupported,
    Play,
    /// Task 020 (SEEK-R02): a series of seeks on the first playable clip with the real window (see `--seek-targets`).
    SeekSeries,
    OpenLoop(usize),
    ShutdownVideo,
    Idle(f32),
}

/// State of the seek-series benchmark (Task 020, SEEK-R02).
#[derive(Debug, Default)]
struct SeekSeries {
    /// Targets in seconds, in the order of the run.
    plan: Vec<f64>,
    next: usize,
    /// 0 waiting for the clip, 1 settling, 2 running.
    phase: u8,
    settle_at: f32,
    gap_until: f32,
    /// The seek in flight: its tag and when it was sent.
    waiting: Option<(u64, Instant)>,
    timeouts: u64,
    rows: Vec<Json>,
    lat: Vec<f64>,
    dec: Vec<f64>,
    dev: Vec<f64>,
}

#[derive(Debug, Clone)]
enum Op {
    Sort(SortKey, bool),
    Game(GameFilter),
    Search(&'static str),
    MinMib(u32),
    Folder,
    Reset,
}

/// State of the `--ui-review` script.
#[derive(Debug, Default)]
struct Review {
    step: u32,
    since: Option<Instant>,
    calm_frames: u32,
    /// Set by the screenshot callback once the file is written.
    shot_done: Option<Arc<std::sync::atomic::AtomicBool>>,
    log: Vec<String>,
    /// Layout rectangles seen in the last frame (min x, width) of the preview panel and the grid, for the review log.
    preview_rect: (f32, f32),
    grid_rect: (f32, f32),
    panels: (f32, f32, f32, f32, f32, f32),
    root: (f32, f32, f32),
}

#[derive(Debug, Default)]
struct Bench {
    steps: VecDeque<Step>,
    cur: Option<Step>,
    begun: Option<Instant>,
    k: usize,
    aux: Vec<f64>,
    marks: Vec<(String, f64)>,
    results: Vec<Json>,
    mem: Vec<Json>,
    done: bool,
    rng: u64,
    ops: Vec<(String, Op)>,
    op_pending: Option<(Instant, u64, String)>,
    snap: [u64; 6],
    flag: bool,
    cpu_max_since: f64,
    played_frames: u64,
    begun_cycle: Option<Instant>,
}

#[derive(Debug, Default)]
struct Rec {
    on: bool,
    intervals: Vec<f64>,
    cpu: Vec<f64>,
    cards: Vec<f64>,
}

/// A film the person asked to open in the player (a library clip or a verified result file).
#[derive(Clone)]
struct OpenTarget {
    path: String,
    codec: Option<String>,
    /// The library marks the file damaged/unsupported.
    damaged: bool,
    /// State of a library entry (`None`: a result file, which exists when it was just verified).
    state: Option<ClipState>,
}

/// The application.
pub struct App {
    args: Args,
    ctx: egui::Context,
    lib: LibraryService,
    /// Folder watcher (Task 017-U); `None` with `--no-watch` and in benchmark runs.
    watcher: Option<crate::watcher::Watcher>,
    q: QueryService,
    thumbs: ThumbService,
    pub(crate) video: Video,
    db_path: PathBuf,
    // query state
    query: ClipQuery,
    gen_no: u64,
    gen_query: ClipQuery,
    shown_gen: u64,
    shown_query: ClipQuery,
    total: i64,
    pages: HashMap<i64, Vec<ClipRow>>,
    page_lru: VecDeque<i64>,
    pending: HashSet<i64>,
    games: Vec<(Option<String>, i64)>,
    folders: Vec<FolderInfo>,
    data_ver_seen: u64,
    last_requery: Instant,
    responses: u64,
    stale_responses: u64,
    last_db_ms: f64,
    // inputs
    search: String,
    sort: SortKey,
    desc: bool,
    game_sel: GameFilter,
    min_mib: u32,
    date_preset: usize,
    date_from: Option<i64>,
    /// Folder selection, tree and saved views (Task 017).
    pub(crate) views: ViewsUi,
    /// Tags, notes, collections, smart collections, grouping and bulk actions (Task 023).
    pub(crate) org: OrgUi,
    /// A count for the rule editor is being computed.
    org_count_pending: bool,
    /// Time of the last look into the screenshot request folder (`--shot-dir`).
    shot_poll: Option<Instant>,
    only_avail: bool,
    list_mode: bool,
    add_path: String,
    /// Test only: while set, the answers of the query thread stay in their channel, so a test fixes the order of "layout" and "data arrived".
    #[cfg(test)]
    hold_answers_for_test: bool,
    /// Answers taken from the library thread while they are held; delivered in one frame when the test lets them go.
    #[cfg(test)]
    held_for_test: Vec<library::service::QueryResponse>,
    /// What the scanner is said to be doing (a test controls the frame in which a scan ends).
    #[cfg(test)]
    status_for_test: Option<library::service::ServiceStatus>,
    /// How many times the typed path was sent.
    #[cfg(test)]
    adds_for_test: u32,
    /// Include sub-folders when a folder is added (default yes).
    add_recursive: bool,
    /// The native folder dialog while it is open (its own thread; polled every frame).
    picker: Option<std::sync::mpsc::Receiver<crate::winshell::Picked>>,
    confirm_remove: Option<i64>,
    game_edit: String,
    /// UI review script (`--ui-review DIR`): screenshots of this window only.
    review: Review,
    // selection / player / notices
    selected: Option<ClipRow>,
    notice: Option<String>,
    preview: Option<egui::TextureHandle>,
    open_tag: u64,
    /// Path of the film the player was last told to open (cleared when it is closed): "Otwórz klip" is active for any OTHER clip (L-111).
    opened_path: Option<String>,
    /// 056C: on a window too narrow for folders + grid + player the player is folded into a thin bar; this is the person's choice to unfold it
    preview_user_open: bool,
    /// Library (057): the tab of the player's tool column; the folder panel and the tool column of a small window are opened on demand.
    player_tab: library_view::PlayerTab,
    nav_open: bool,
    /// The "Add folder" form is to be opened in the next frame (the button of the empty library).
    add_open: bool,
    tools_open: bool,
    details_open: bool,
    /// A film waiting for the answer to "the open film has an unsaved edit" (never opened and never discarded without that answer).
    pending_open: Option<OpenTarget>,
    open_t: Option<(u64, Instant)>,
    open_lat: Vec<f64>,
    seek_tag: u64,
    seek_t: Option<(u64, Instant)>,
    seek_lat: Vec<f64>,
    seek_pos: f32,
    /// Local copy of the per-track controls (gain, muted) so that sliders do not jump while the player thread publishes its state.
    ui_tracks: Vec<(f32, bool)>,
    /// The seek bar is being dragged (it then shows the dragged position instead of the player's).
    seek_drag: bool,
    /// The advanced filters row of the top bar is expanded (Task 020).
    filters_open: bool,
    /// The "O MomentForge" window.
    about: crate::about::About,
    /// Task 034: the window picker ("Nagrywanie okna").
    recorder: crate::recorder_ui::Recorder,
    /// Task 035 (ADR 0067): the global hotkeys (settings panel + dispatcher); nothing is registered unless the settings switch hotkeys on.
    hotkeys: crate::hotkey_ui::HotkeyPanel,
    /// Task 048 (ADR 0076): the Instant Replay section (state, controls, the two replay hotkeys); in this version its backend is "not released".
    replay: crate::replay_ui::ReplayPanel,
    /// Task 037 (LOC-1, ADR 0069): the interface language (setting, automatic choice, window).
    language: crate::language_ui::Language,
    /// The language the window title was last set in (the title follows a switch without a restart).
    title_lang: Option<localization::Lang>,
    /// Task 055: the screen shown (Start / Library / Recording), the moment it changed (the 150 ms transition) and the one drawn the frame before.
    screen: crate::start_ui::Screen,
    screen_since: Option<Instant>,
    /// Task 056: whether the editor was open the frame before (opening it brings the Library forward; leaving it for another screen is the user's choice).
    editor_was_active: bool,
    /// The decoration of the Start screen (computed once per size), the brand icon and the three latest clips of the Start screen.
    start_cache: crate::start_ui::StartCache,
    brand: Option<egui::TextureHandle>,
    recent: Vec<ClipRow>,
    /// Total clips of the library as the Start screen last heard it (None until the first answer) and whether the list needs a new question.
    recent_total: Option<i64>,
    recent_stale: bool,
    /// State of the seek-series benchmark.
    seek_series: SeekSeries,
    /// Time of the last fast preview seek sent while the seek bar is dragged (Task 020: at most one every 120 ms).
    seek_preview_at: Option<Instant>,
    /// Master volume (gain, muted); persists across clips.
    ui_master: (f32, bool),
    /// Phase 04-A: the multi-range editor (bottom panel) and the experimental FFmpeg playback switch.
    pub(crate) editor: crate::editor_ui::EditorUi,
    ffmpeg_mode: bool,
    script: Option<crate::editor_script::Script>,
    /// Scripted recovery check (`--recovery-selftest`, Task 017-U).
    rscript: Option<crate::recovery_script::RecoveryScript>,
    frame_to_ui: Vec<f64>,
    // thumbnails
    textures: HashMap<i64, Tex>,
    tex_bytes: usize,
    tex_limit: usize,
    failed: HashMap<i64, String>,
    last_wants: Vec<String>,
    tex_evicted: u64,
    // layout memo
    scroll_set: Option<f32>,
    scroll_y: f32,
    content_h: f32,
    viewport_h: f32,
    cards_drawn: usize,
    /// Visible cards whose row data has arrived, and how many of them still wait for a thumbnail (bench: "settled" definition).
    visible_with_data: usize,
    visible_wanting: usize,
    /// Visible cards that can have a thumbnail (not a placeholder, not failed): the bench needs some before it times the thumbnails.
    visible_decodable: usize,
    /// Columns and card height of the grid as last drawn (the bench scrolls by them).
    grid_cols: usize,
    grid_item_h: f32,
    first_idx: i64,
    last_idx: i64,
    // measurement
    started: Instant,
    last_start: Option<Instant>,
    frames_total: u64,
    rec: Rec,
    first_page_ms: Option<f64>,
    db_open_ms: f64,
    mem: Vec<MemPoint>,
    bench: Bench,
}

type BoxErr = Box<dyn std::error::Error + Send + Sync>;

pub(crate) fn setup_fonts(ctx: &egui::Context) {
    // No bundled fonts (their licences would enter the dependency list): the system UI font is loaded at run time.
    let mut fonts = egui::FontDefinitions::default();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    for (name, file, family) in [
        ("segoe", "segoeui.ttf", egui::FontFamily::Proportional),
        ("consolas", "consola.ttf", egui::FontFamily::Monospace),
    ] {
        if let Ok(bytes) = std::fs::read(std::path::Path::new(&windir).join("Fonts").join(file)) {
            fonts.font_data.insert(
                name.to_string(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, name.to_string());
        }
    }
    ctx.set_fonts(fonts);
}

/// A stable accessibility id for a control, independent of the shown text and of the interface language.
fn stable_id(ui: &egui::Ui, r: &egui::Response, id: &str) {
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_author_id(id.to_string()));
}

impl App {
    /// Opens the library and starts the services.
    ///
    /// # Errors
    /// The database or a service thread could not be started.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        args: Args,
        at_start: MemPoint,
        language: crate::language_ui::Language,
    ) -> Result<Self, BoxErr> {
        setup_fonts(&cc.egui_ctx);
        crate::theme::apply(&cc.egui_ctx);
        if args.ppp > 0.0 {
            cc.egui_ctx.set_pixels_per_point(args.ppp);
        }
        let mut mem = vec![at_start, MemPoint::capture("renderer_ready")];
        args.dirs.ensure()?;
        let db_path = args.dirs.db_path();
        let t = Instant::now();
        let mut lib = Library::open(&db_path)?;
        let db_open_ms = ms_since(t);
        mem.push(MemPoint::capture("library_db_open"));
        for p in &args.add_folders {
            if let Err(e) = lib.add_folder(p, true, None) {
                eprintln!("add-folder {}: {e}", p.display()); // already in the library is fine
            }
        }
        let wake: Wakeup = {
            let c = cc.egui_ctx.clone();
            Arc::new(move || c.request_repaint())
        };
        let svc = LibraryService::start(lib, ScanOptions::default(), Some(Arc::clone(&wake)))?;
        let watcher = if args.no_watch || args.bench.is_some() {
            None
        } else {
            crate::watcher::Watcher::start(
                svc.cmd_sender(),
                Some(Arc::clone(&wake)),
                crate::watcher::WatcherOptions::from_env(),
            )
            .ok()
        };
        let views_wake = Arc::clone(&wake);
        let q = QueryService::start(&db_path, Some(wake))?;
        let views = ViewsUi::new(&db_path, views_wake);
        let cache = ThumbCache::open(&args.dirs.thumbs, args.thumb_disk_mib * 1_048_576)?;
        let thumbs = ThumbService::start(
            ThumbConfig::default(),
            Arc::new(cache),
            Arc::new(MfThumbGenerator),
        );
        let tex_limit = args.thumb_mem_mib * 1_048_576;
        // the application opens on Start; a scripted run (benchmarks, self-tests, the review script) works on the Library, as before
        let scripted = args.bench.is_some()
            || args.ui_review.is_some()
            || args.editor_selftest.is_some()
            || args.recovery_selftest.is_some()
            || args.recovery_file.is_some()
            || args.seek_targets.is_some()
            || args.selftest_cycles > 0;
        let initial_screen = args.screen.unwrap_or(if scripted {
            crate::start_ui::Screen::Library
        } else {
            crate::start_ui::Screen::Start
        });
        let open_recorder = initial_screen == crate::start_ui::Screen::Recording;
        let mut app = Self {
            ctx: cc.egui_ctx.clone(),
            lib: svc,
            watcher,
            q,
            thumbs,
            // audible only in the interactive window: benchmarks and `--no-audio` use the silent output
            video: Video::new(cc.egui_ctx.clone(), args.bench.is_none() && !args.no_audio),
            db_path,
            query: ClipQuery::default(),
            gen_no: 0,
            gen_query: ClipQuery::default(),
            shown_gen: 0,
            shown_query: ClipQuery::default(),
            total: 0,
            pages: HashMap::new(),
            page_lru: VecDeque::new(),
            pending: HashSet::new(),
            games: Vec::new(),
            folders: Vec::new(),
            data_ver_seen: 0,
            last_requery: Instant::now(),
            responses: 0,
            stale_responses: 0,
            last_db_ms: 0.0,
            search: String::new(),
            sort: SortKey::Date,
            desc: true,
            game_sel: GameFilter::Any,
            min_mib: 0,
            date_preset: 0,
            date_from: None,
            views,
            org: OrgUi::new(
                std::fs::read_to_string(args.dirs.root.join("org-settings.txt"))
                    .map(|t| OrgSettings::parse(&t))
                    .unwrap_or_default(),
                crate::winshell::local_utc_offset_min(),
            ),
            org_count_pending: false,
            shot_poll: None,
            only_avail: false,
            list_mode: false,
            add_path: String::new(),
            #[cfg(test)]
            hold_answers_for_test: false,
            #[cfg(test)]
            held_for_test: Vec::new(),
            #[cfg(test)]
            status_for_test: None,
            #[cfg(test)]
            adds_for_test: 0,
            add_recursive: true,
            picker: None,
            confirm_remove: None,
            game_edit: String::new(),
            selected: None,
            notice: None,
            preview: None,
            open_tag: 1,
            opened_path: None,
            preview_user_open: false,
            player_tab: library_view::PlayerTab::default(),
            nav_open: false,
            add_open: false,
            tools_open: false,
            details_open: false,
            pending_open: None,
            open_t: None,
            open_lat: Vec::new(),
            seek_tag: 1_000,
            seek_t: None,
            seek_lat: Vec::new(),
            seek_pos: 0.0,
            review: Review::default(),
            ui_tracks: Vec::new(),
            seek_drag: false,
            filters_open: false,
            about: crate::about::About::default(),
            recorder: crate::recorder_ui::Recorder::new(args.recorder.clone()),
            hotkeys: crate::hotkey_ui::HotkeyPanel::new(&args.dirs.settings),
            replay: crate::replay_ui::ReplayPanel::new(&args.dirs.settings),
            language,
            title_lang: None,
            screen: initial_screen,
            screen_since: None,
            editor_was_active: false,
            start_cache: crate::start_ui::StartCache::default(),
            brand: Some(cc.egui_ctx.load_texture(
                "mf-brand",
                egui::ColorImage::from_rgba_unmultiplied(
                    [256, 256],
                    include_bytes!("../../../assets/branding/derived/window-icon-256.rgba"),
                ),
                egui::TextureOptions::LINEAR,
            )),
            recent: Vec::new(),
            recent_total: None,
            recent_stale: true,
            seek_series: SeekSeries::default(),
            seek_preview_at: None,
            ui_master: (1.0, false),
            editor: crate::editor_ui::EditorUi::new(
                args.ffmpeg_dir.clone(),
                Some(args.dirs.root.join("jobs")),
            ),
            ffmpeg_mode: false,
            script: args.editor_selftest.clone().map(|f| {
                crate::editor_script::Script::new(
                    f,
                    args.out.clone(),
                    args.selftest_ranges.as_deref(),
                    args.selftest_cycles,
                    args.selftest_shot,
                )
            }),
            rscript: args.recovery_selftest.clone().and_then(|ph| {
                args.recovery_file.clone().map(|f| {
                    crate::recovery_script::RecoveryScript::new(
                        &ph,
                        f,
                        args.out.clone(),
                        args.recovery_expect.clone(),
                        args.recovery_state.clone(),
                        args.recovery_crash.clone(),
                    )
                })
            }),
            frame_to_ui: Vec::new(),
            textures: HashMap::new(),
            tex_bytes: 0,
            tex_limit,
            failed: HashMap::new(),
            last_wants: Vec::new(),
            tex_evicted: 0,
            scroll_set: None,
            scroll_y: 0.0,
            content_h: 0.0,
            viewport_h: 600.0,
            cards_drawn: 0,
            visible_with_data: 0,
            visible_wanting: 0,
            visible_decodable: 0,
            grid_cols: 1,
            grid_item_h: 200.0,
            first_idx: 0,
            last_idx: 0,
            started: Instant::now(),
            last_start: None,
            frames_total: 0,
            rec: Rec::default(),
            first_page_ms: None,
            db_open_ms,
            mem,
            bench: Bench::default(),
            args,
        };
        if !app.args.no_scan && app.args.bench.is_none()
            || (app.args.bench.is_some() && !app.args.add_folders.is_empty() && !app.args.no_scan)
        {
            app.lib.send(Cmd::ScanAll);
        }
        if app.args.bench.is_none() {
            app.editor.enable_projects(app.db_path.clone());
        }
        #[cfg(test)]
        app.hotkeys.use_fictional_registrar();
        app.requery(true, true);
        app.build_bench();
        app.recorder.set_open(open_recorder);
        Ok(app)
    }

    // ---- queries -----------------------------------------------------------------------------------------------------------------------------

    fn requery(&mut self, reset_scroll: bool, facets: bool) {
        self.recent_stale = true;
        self.gen_no += 1;
        self.gen_query = self.query.clone();
        self.last_requery = Instant::now();
        let anchor = if reset_scroll {
            0
        } else {
            self.first_idx.max(0) / PAGE
        };
        if reset_scroll {
            self.scroll_set = Some(0.0);
        }
        self.q.submit(QueryRequest {
            generation: self.gen_no,
            query: Arc::new(self.query.clone()),
            pages: vec![(anchor * PAGE, PAGE), ((anchor + 1) * PAGE, PAGE)],
            want_count: true,
            want_facets: facets,
            want_groups: self.query.group_by.is_some(),
            ..QueryRequest::default()
        });
        if facets {
            self.request_aux(true);
        }
    }

    /// Asks the query thread for the side lists (tags, collections) and for the tags and note of the selected clip. These answers do not
    /// depend on the list generation, so a newer list question never discards them.
    fn request_aux(&mut self, lists: bool) {
        let sel = self
            .selected
            .as_ref()
            .filter(|r| !r.identity.is_empty())
            .map(|r| r.identity.clone());
        if !lists && sel.is_none() {
            return;
        }
        self.q.submit(QueryRequest {
            aux: true,
            query: Arc::new(ClipQuery::default()),
            want_org: lists,
            tags_of: sel.iter().cloned().collect(),
            note_of: sel,
            ..QueryRequest::default()
        });
    }

    /// The rule filter the current organisation state stands for (relative dates are resolved NOW; a rule that cannot be read or points to a
    /// deleted tag or collection shows nothing and says why: it is never ignored).
    fn org_rule_filter(&self) -> RuleFilter {
        if let Some(e) = &self.org.rule_error {
            return RuleFilter::Invalid(e.clone());
        }
        if self.org.refs_pending() {
            // the tag/collection lists have not arrived: a rule that mentions them must not run on a guess (NOT tag would show too much)
            return RuleFilter::Invalid("wczytywanie tagów i kolekcji…".into());
        }
        if let Some(d) = self.org.dangling() {
            return RuleFilter::Invalid(d.to_string());
        }
        match &self.org.rule {
            None => RuleFilter::None,
            Some(r) => match r.compile(&self.org.env()) {
                Ok(c) => RuleFilter::Active(c),
                Err(e) => RuleFilter::Invalid(e.to_string()),
            },
        }
    }

    fn apply_inputs(&mut self) {
        // read at every query: a long session crosses daylight-saving changes
        self.org.utc = crate::winshell::local_utc_offset_min();
        let q = ClipQuery {
            sort: self.sort,
            descending: self.desc,
            scope: self.views.scope(),
            dir: self.views.dir_filter(),
            favorites_only: self.views.fav_only,
            game: self.game_sel.clone(),
            min_size: (self.min_mib > 0).then(|| i64::from(self.min_mib) * 1_048_576),
            date_from_ms: self.date_from,
            search: self.search.trim().to_string(),
            only_available: self.only_avail,
            rule: self.org_rule_filter(),
            tag: self.org.tag,
            collection: self.org.collection,
            search_notes: self.org.search_notes,
            group_by: self.org.group_by,
            utc_offset_min: self.org.utc,
            ..ClipQuery::default()
        };
        if q != self.query {
            // the list definition changed: ticked clips that are not in the new list must not be acted on by mistake
            self.org.clear_selection();
            self.query = q;
            self.requery(true, false);
        }
    }

    fn on_response(&mut self, r: QueryResponse) {
        self.responses += 1;
        if let Some(e) = &r.error {
            self.notice = Some(Msg::new("notice.query").text("why", e.clone()).render());
            if r.aux {
                self.org_count_pending = false;
                if let Some(ed) = &mut self.org.editor {
                    ed.count_pending = false;
                }
            }
            return;
        }
        if r.aux {
            self.on_aux(r);
            return;
        }
        if r.generation != self.gen_no {
            self.stale_responses += 1; // an answer to a question the user has already replaced
            return;
        }
        self.last_db_ms = r.db_ms;
        if r.generation != self.shown_gen {
            // first answer of a new generation: swap the whole cache at once (the old rows stayed visible until now)
            self.pages.clear();
            self.page_lru.clear();
            self.pending.clear();
            self.shown_gen = r.generation;
            self.shown_query = self.gen_query.clone();
        }
        let folders_arrived = r.folders.is_some();
        if let Some(t) = r.total {
            self.total = t;
        }
        if let Some(g) = r.games {
            self.games = g;
        }
        if let Some(g) = r.groups {
            self.org.groups = g;
        } else if self.query.group_by.is_none() {
            self.org.groups.clear();
        }
        if let Some(f) = r.folders {
            self.folders = f;
            self.sync_watcher();
        }
        for (off, rows) in r.pages {
            let p = off / PAGE;
            // the selected clip follows the index (a favourite or a game set a moment ago is shown at once)
            let fresh = self
                .selected
                .as_ref()
                .and_then(|sel| rows.iter().find(|x| x.id == sel.id))
                .cloned();
            if let Some(fresh) = fresh {
                let upgraded = self
                    .selected
                    .as_ref()
                    .is_some_and(|s| s.identity != fresh.identity);
                if upgraded {
                    // the identity of the clip changed (placeholder -> fingerprint): the note is looked up again under the new one
                    self.org.on_select(&fresh);
                    self.selected = Some(fresh);
                    self.request_aux(false);
                } else {
                    self.selected = Some(fresh);
                }
            }
            self.pending.remove(&p);
            self.pages.insert(p, rows);
            self.touch_page(p);
        }
        while self.pages.len() > MAX_PAGES {
            if let Some(old) = self.page_lru.pop_front() {
                self.pages.remove(&old);
            } else {
                break;
            }
        }
        if folders_arrived && let Some(spec) = self.views.take_restore() {
            self.apply_spec(&spec); // the view of the previous run, once the folders are known
        }
    }

    /// Makes a saved or restored view the current one (the list is then produced from the index; nothing is scanned).
    pub(crate) fn apply_spec(&mut self, spec: &ViewSpec) {
        let (q, missing) = spec.to_query(&self.folders);
        self.views.missing = missing;
        self.views.adopt(&q, None);
        self.sort = spec.sort;
        self.desc = spec.descending;
        self.game_sel = q.game.clone();
        self.search = spec.search.clone();
        self.list_mode = spec.list_mode;
        self.org.rule = spec.rule.clone();
        self.org.rule_error = spec.rule_error.clone();
        self.org.tag = spec.tag;
        self.org.collection = spec.collection;
        self.org.search_notes = spec.search_notes;
        self.org.group_by = spec.group_by;
        self.org.source = match (spec.smart, spec.tag, spec.collection) {
            (_, Some(t), None) if spec.rule.is_none() => Source::Tag(t),
            (_, None, Some(c)) if spec.rule.is_none() => Source::Collection(c),
            (true, _, _) => self
                .views
                .saved
                .iter()
                .find(|v| v.spec.name == spec.name)
                .map_or(Source::Custom, |v| Source::Smart(v.id)),
            (false, None, None) => Preset::ALL
                .iter()
                .find(|p| crate::org_ui::preset_rule(**p, &self.org.settings) == spec.rule)
                .map_or(Source::Custom, |p| Source::Preset(*p)),
            _ => Source::Custom,
        };
        self.apply_inputs();
    }

    /// Switches what defines the list (a preset, one tag, one collection) without touching folders, search or filters.
    fn set_source(&mut self, src: Source) {
        self.org.rule_error = None;
        self.org.tag = None;
        self.org.collection = None;
        self.org.rule = None;
        match &src {
            Source::Preset(p) => self.org.rule = crate::org_ui::preset_rule(*p, &self.org.settings),
            Source::Tag(id) => self.org.tag = Some(*id),
            Source::Collection(id) => self.org.collection = Some(*id),
            Source::Smart(id) => {
                if let Some(v) = self.views.saved.iter().find(|v| v.id == *id).cloned() {
                    self.org.source = src;
                    self.apply_spec(&v.spec);
                    return;
                }
            }
            Source::Custom => {}
        }
        self.org.source = src;
        self.apply_inputs();
    }

    /// The saved-view description of the current state, with the organisation parts.
    fn current_spec(&self, name: &str) -> ViewSpec {
        let smart = matches!(self.org.source, Source::Smart(_));
        ViewSpec::from_query(name, &self.query, &self.folders, self.list_mode)
            .with_organization(
                smart,
                self.org.rule.clone(),
                self.org.tag,
                self.org.collection,
                self.org.search_notes,
                self.org.group_by,
            )
            .with_rule_error(self.org.rule_error.clone())
    }

    /// Ticks the clips whose rows are loaded (at most the bulk limit); clips of pages that were never loaded are not touched.
    fn select_loaded(&mut self) {
        let hidden = self.hidden_ranges();
        let ids: Vec<i64> = (0..self.total.min(library::organize::MAX_BULK as i64))
            .filter(|i| !hidden.iter().any(|(a, b)| (*a..*b).contains(i)))
            .filter_map(|i| self.row(i).map(|r| r.id))
            .collect();
        self.org.add_range(ids);
    }

    /// List-index ranges of the clips inside collapsed groups (not drawn, so never ticked by a range or by "select all").
    fn hidden_ranges(&self) -> Vec<(i64, i64)> {
        let total = self.total.max(0);
        let Some(by) = self
            .query
            .group_by
            .filter(|_| self.org.groups.iter().map(|g| g.clips).sum::<i64>() == total && total > 0)
        else {
            return Vec::new();
        };
        let code = group_code(by);
        let mut start = 0;
        let mut out = Vec::new();
        for g in &self.org.groups {
            if self.org.collapsed.contains(&(code, g.key.clone())) {
                out.push((start, start + g.clips));
            }
            start += g.clips;
        }
        out
    }

    /// List index of a clip among the loaded rows of the current list.
    fn loaded_index_of(&self, id: i64) -> Option<i64> {
        self.pages.iter().find_map(|(p, rows)| {
            rows.iter()
                .position(|r| r.id == id)
                .map(|k| p * PAGE + k as i64)
        })
    }

    fn on_aux(&mut self, r: QueryResponse) {
        if r.generation == RECENT_GEN {
            self.recent = r
                .pages
                .into_iter()
                .next()
                .map(|(_, rows)| rows)
                .unwrap_or_default();
            self.recent_total = r.total;
            return;
        }
        if let Some(t) = r.tags {
            self.org.lists.tags = t;
        }
        if let Some(c) = r.collections {
            self.org.lists.collections = c;
            self.org.lists.loaded = true;
            // a source that no longer exists must not leave the list silently empty or silently widened
            let gone = match self.org.source {
                Source::Tag(id) => !self.org.lists.tags.iter().any(|t| t.id == id),
                Source::Collection(id) => !self.org.lists.collections.iter().any(|c| c.id == id),
                _ => false,
            };
            if gone {
                self.notice = Some(
                    "Wybrany tag lub kolekcja została usunięta; pokazano wszystkie klipy.".into(),
                );
                self.set_source(Source::Preset(Preset::All));
            } else if self.org.rule.is_some()
                || self.org.tag.is_some()
                || self.org.collection.is_some()
            {
                self.apply_inputs(); // a rule that refers to something that was deleted now shows nothing and says why
            }
        }
        if let Some((identity, text)) = r.note
            && self
                .selected
                .as_ref()
                .is_some_and(|s| s.identity == identity)
        {
            self.org.sel_tags = r
                .tags_of
                .and_then(|m| m.get(&identity).cloned())
                .unwrap_or_default();
            self.org.note_arrived(&identity, text);
        }
        if let Some(n) = r.total {
            self.org_count_pending = false;
            if let Some(ed) = &mut self.org.editor {
                ed.count = Some(n);
                ed.count_pending = false;
            }
        }
    }

    /// Carries out what the organisation widgets asked for during the frame.
    fn process_acts(&mut self) {
        let acts = std::mem::take(&mut self.org.acts);
        for a in acts {
            match a {
                Act::Preset(p) => self.set_source(Source::Preset(p)),
                Act::Tag(id) => self.set_source(Source::Tag(id)),
                Act::Collection(id) => self.set_source(Source::Collection(id)),
                Act::Op(op) => {
                    self.lib.send(Cmd::Org(op));
                }
                Act::SaveSmart(id, name, rule) => self.save_smart(id, &name, rule),
                Act::CountRule(rule) => {
                    if !self.org_count_pending {
                        self.org_count_pending = true;
                        let q = ClipQuery {
                            rule: match rule.compile(&self.org.env()) {
                                Ok(c) => RuleFilter::Active(c),
                                Err(e) => RuleFilter::Invalid(e.to_string()),
                            },
                            ..ClipQuery::default()
                        };
                        self.q.submit(QueryRequest {
                            aux: true,
                            query: Arc::new(q),
                            want_count: true,
                            ..QueryRequest::default()
                        });
                    }
                }
                Act::SettingsChanged => {
                    let _ = std::fs::write(
                        self.args.dirs.root.join("org-settings.txt"),
                        self.org.settings.encode(),
                    );
                    if let Source::Preset(p) = self.org.source
                        && matches!(p, Preset::Large | Preset::WithinLimit)
                    {
                        self.set_source(Source::Preset(p));
                    }
                }
                Act::DeleteSmart(id) => {
                    self.views.delete_view(id);
                    if self.org.source == Source::Smart(id) {
                        self.set_source(Source::Preset(Preset::All));
                    }
                }
            }
        }
    }

    fn save_smart(&mut self, id: Option<i64>, name: &str, rule: library::rules::Rule) {
        // editing keeps the folders, filters and layout stored with the collection; only the name and the rule change
        let mut spec = id
            .and_then(|i| self.views.saved.iter().find(|v| v.id == i))
            .map(|v| v.spec.clone())
            .unwrap_or_default();
        spec.name = name.to_string();
        spec.smart = true;
        spec.rule_error = None;
        spec.rule = Some(rule);
        match self.views.save_smart(id, &spec) {
            Ok(new_id) => {
                self.org.editor = None;
                self.notice = Some(Msg::new("notice.smart-saved").text("name", name).render());
                self.set_source(Source::Smart(new_id));
            }
            Err(e) => {
                if let Some(ed) = &mut self.org.editor {
                    ed.error = Some(e);
                }
            }
        }
    }

    fn touch_page(&mut self, p: i64) {
        if let Some(pos) = self.page_lru.iter().position(|x| *x == p) {
            self.page_lru.remove(pos);
        }
        self.page_lru.push_back(p);
    }

    fn row(&self, idx: i64) -> Option<&ClipRow> {
        self.pages
            .get(&(idx / PAGE))
            .and_then(|p| p.get((idx % PAGE) as usize))
    }

    // ---- thumbnails --------------------------------------------------------------------------------------------------------------------------

    fn insert_texture(&mut self, id: i64, size: i64, modified: Option<i64>, img: egui::ColorImage) {
        while self.tex_bytes + TILE_BYTES > self.tex_limit && !self.textures.is_empty() {
            let oldest = self
                .textures
                .iter()
                .min_by_key(|(_, t)| t.last_used.get())
                .map(|(k, _)| *k);
            if let Some(k) = oldest {
                self.textures.remove(&k);
                self.tex_bytes = self.tex_bytes.saturating_sub(TILE_BYTES);
                self.tex_evicted += 1;
            }
        }
        let handle = self
            .ctx
            .load_texture(format!("t{id}"), img, egui::TextureOptions::LINEAR);
        if self
            .textures
            .insert(
                id,
                Tex {
                    handle,
                    size,
                    modified,
                    last_used: Cell::new(self.frames_total),
                },
            )
            .is_none()
        {
            self.tex_bytes += TILE_BYTES;
        }
    }

    fn poll_thumbs(&mut self) {
        for r in self.thumbs.poll(8) {
            match r.result {
                Ok(t) => {
                    // the row may have changed since the request: only accept a thumbnail for the row's current file version
                    let cur = self
                        .pages
                        .values()
                        .flatten()
                        .chain(self.recent.iter())
                        .find(|row| row.id == r.id)
                        .map(|row| (row.size_bytes, row.modified_ms));
                    if let Some((size, modified)) = cur {
                        let img = egui::ColorImage::from_rgb([t.w as usize, t.h as usize], &t.rgb);
                        self.insert_texture(r.id, size, modified, img);
                    }
                }
                Err(e) => {
                    if self.failed.len() >= 4096 {
                        self.failed.clear();
                    }
                    self.failed.insert(r.id, e);
                }
            }
        }
    }

    // ---- actions -----------------------------------------------------------------------------------------------------------------------------

    fn select(&mut self, row: &ClipRow) {
        self.seek_pos = 0.0;
        self.game_edit = row.game.clone().unwrap_or_default();
        self.org.on_select(row);
        self.selected = Some(row.clone());
        self.notice = None;
        self.request_aux(false);
    }

    /// Opens the selected clip in the limited player, or explains why it cannot.
    fn open_selected(&mut self) {
        let Some(row) = self.selected.clone() else {
            return;
        };
        let target = OpenTarget {
            path: row.path.clone(),
            codec: row.video_codec.clone(),
            damaged: matches!(row.meta_state, MetaState::Damaged | MetaState::Unsupported),
            state: Some(row.state),
        };
        self.request_open(target, false);
    }

    /// Opens a published, verified result file (the file the save reported, not a predicted name). The file need not be in the current library view and
    /// the library is not rescanned.
    fn open_result(&mut self, path: &std::path::Path, codec: Option<String>) {
        let state = if path.is_file() {
            ClipState::Available
        } else {
            ClipState::Missing
        };
        let target = OpenTarget {
            path: path.to_string_lossy().into_owned(),
            codec,
            damaged: false,
            state: Some(state),
        };
        // when the file is shown in the current list, select it too (no query is made)
        self.request_open(target, false);
    }

    /// Opens `t` in the player: closes the film that is open now (the player releases its decoder, audio and frame queue), cancels what the old film still
    /// had pending, and — when the open film has an unsaved edit — asks first. Nothing is ever discarded without that answer.
    fn request_open(&mut self, t: OpenTarget, discard: bool) {
        let (path, damaged) = (t.path.clone(), t.damaged);
        let (hevc_codec, state) = (t.codec.clone(), t.state.unwrap_or(ClipState::Available));
        // H.264 always takes the Media Foundation path. HEVC only when the owner switched the experimental FFmpeg mode on AND configured the folder;
        // otherwise the clip is refused with the reason (never a silent switch of backend).
        let hevc = hevc_codec.as_deref() == Some("hevc");
        let ffmpeg = self.editor.ffmpeg_dir().map(std::path::Path::to_path_buf);
        let use_ffmpeg = hevc && self.ffmpeg_mode && ffmpeg.is_some();
        let unplayable = match state {
            ClipState::Missing => Some(localization::t("open.missing")),
            ClipState::Unavailable => Some(localization::t("open.offline")),
            ClipState::Available if use_ffmpeg && !damaged => None,
            ClipState::Available => {
                video::unsupported_reason(hevc_codec.as_deref(), damaged).map(|m| {
                    if hevc && !damaged {
                        let how = Msg::new(if ffmpeg.is_none() {
                            "open.hevc.start"
                        } else {
                            "open.hevc.switch"
                        });
                        format!("{} {}", m.render(), Msg::new("open.hevc").sub("how", how))
                    } else {
                        m.render()
                    }
                })
            }
        };
        if let Some(msg) = unplayable {
            self.video.send(VCmd::Close);
            self.notice = Some(msg);
            return;
        }
        // the editor shows ONE clip; opening another one ends the editing session. A running save (or a queued export) is NOT cancelled by this: the
        // open is refused until it ends, so its plan and its source stay as they were
        if self.editor.saving() {
            self.notice = Some(localization::t("open.saving"));
            return;
        }
        if !discard && self.editor.has_unsaved_edit() {
            self.pending_open = Some(t);
            return;
        }
        if self.editor.is_active() {
            self.editor.close();
        }
        self.notice = None;
        // what the old film left for the window: its preview frame and its pending seek
        self.preview = None;
        self.seek_t = None;
        self.seek_drag = false;
        self.opened_path = Some(path.clone());
        self.preview_user_open = true; // opening a clip shows it, also on a narrow window
        self.open_tag += 1;
        self.open_t = Some((self.open_tag, Instant::now()));
        self.video.send(VCmd::Open {
            path,
            max_out: PREVIEW_MAX,
            tag: self.open_tag,
            ffmpeg: if use_ffmpeg { ffmpeg } else { None },
            audio_offsets: Vec::new(),
            closed_gop: false,
        });
    }

    /// The question "the open film has an unsaved edit": stay, or discard it consciously and open the other film. Saving is done in the editor panel
    /// (fast save, exact save, export); there is no automatic save and nothing is written from here.
    fn open_dialog(&mut self, ctx: &egui::Context) {
        let Some(t) = &self.pending_open else { return };
        let name = std::path::Path::new(&t.path)
            .file_name()
            .map_or_else(|| t.path.clone(), |n| n.to_string_lossy().into_owned());
        let mut action = 0; // 1 = stay, 2 = discard and open
        egui::Window::new("Niezapisane zmiany w otwartym filmie")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(format!(
                    "Otwarty film ma zakresy lub ustawienia, których nie zapisano ani nie wyeksportowano. Otwarcie „{name}” je odrzuci."
                ));
                ui.label("Żeby je zachować, zostań przy filmie i użyj zapisu lub eksportu w panelu edytora.");
                ui.horizontal(|ui| {
                    if ui.button("Zostań przy bieżącym filmie").clicked() {
                        action = 1;
                    }
                    if ui.button("Odrzuć zmiany i otwórz").clicked() {
                        action = 2;
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            action = 1;
        }
        match action {
            1 => self.pending_open = None,
            2 => {
                if let Some(t) = self.pending_open.take() {
                    self.request_open(t, true);
                }
            }
            _ => {}
        }
    }

    /// True once a decoded preview frame has been uploaded (the self-test waits for it).
    pub(crate) fn has_preview_frame(&self) -> bool {
        self.preview.is_some()
    }

    fn pump_video(&mut self) {
        if let Some(f) = self.video.take_frame() {
            let img = egui::ColorImage::from_rgba_unmultiplied(
                [f.size.0 as usize, f.size.1 as usize],
                &f.rgba,
            );
            match self.preview.as_mut() {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => {
                    self.preview = Some(self.ctx.load_texture(
                        "preview",
                        img,
                        egui::TextureOptions::LINEAR,
                    ))
                }
            }
            self.bench.played_frames += 1;
            let done = Instant::now();
            if self.rec.on {
                self.frame_to_ui
                    .push(done.duration_since(f.ready).as_secs_f64() * 1e3);
            }
            if let Some((tag, t)) = self.open_t
                && f.tag == tag
            {
                self.open_lat
                    .push(done.duration_since(t).as_secs_f64() * 1e3);
                self.open_t = None;
            }
            if let Some((tag, t)) = self.seek_t
                && f.tag == tag
            {
                self.seek_lat
                    .push(done.duration_since(t).as_secs_f64() * 1e3);
                self.seek_t = None;
            }
        }
        let info = self.video.info();
        if let Some(e) = info.error {
            self.notice = Some(Msg::new("notice.player").text("why", e).render());
        }
    }

    // ---- drawing -----------------------------------------------------------------------------------------------------------------------------

    /// True when the library writer has finished the startup scan (nothing scanning, nothing queued, a report exists).
    pub(crate) fn scan_idle(&self) -> bool {
        let st = self.lib.status();
        st.scanning.is_none() && st.pending == 0 && st.last_report.is_some()
    }

    /// Path of the library database.
    pub(crate) fn db_path(&self) -> &std::path::Path {
        &self.db_path
    }

    /// Tells the watcher which folders to observe and whether the user is busy playing or editing.
    fn sync_watcher(&mut self) {
        let Some(w) = &self.watcher else { return };
        w.set_folders(
            self.folders
                .iter()
                .map(|f| crate::watcher::WatchedFolder {
                    id: f.id,
                    path: PathBuf::from(&f.path),
                    recursive: f.recursive,
                })
                .collect(),
        );
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        // a stable accessibility id, independent of the shown text and of the interface language
        let id = |ui: &egui::Ui, r: &egui::Response, id: &str| {
            ui.ctx()
                .accesskit_node_builder(r.id, |n| n.set_author_id(id.to_string()));
        };
        let narrow = ui.ctx().content_rect().width() < SMALL_WINDOW_W;
        ui.add_space(8.0);
        // Row 1 (057): the title (in a small window: the named entry to the views and folders), search, filters, a short sort, grid / list, more
        ui.horizontal(|ui| {
            if narrow {
                let r = ui
                    .selectable_label(self.nav_open, t("lib.panel"))
                    .on_hover_text(t("lib.panel.hint"));
                id(ui, &r, "mf.nav.panel");
                if r.clicked() {
                    self.nav_open = !self.nav_open;
                }
            } else {
                ui.label(
                    egui::RichText::new(t("lib.title"))
                        .strong()
                        .size(28.0)
                        .color(crate::theme::TEXT),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // right to left: the last control is added first
                let more = ui.menu_button(t("lib.more"), |ui| {
                    ui.set_min_width(220.0);
                    changed |= ui.checkbox(&mut self.desc, t("nav.descending")).changed();
                    changed |= ui
                        .checkbox(&mut self.org.search_notes, t("nav.search-notes"))
                        .on_hover_text(t("nav.search-notes.hint"))
                        .changed();
                    // an HEVC clip is refused until the switch is on, so the switch cannot live only in the player of an opened clip
                    let r = ui
                        .checkbox(&mut self.ffmpeg_mode, t("pl.ffmpeg"))
                        .on_hover_text(t("pl.ffmpeg.hint"));
                    id(ui, &r, "mf.lib.hevc");
                    if let Some(w) = &self.watcher {
                        let st = w.status();
                        let mut on = st.enabled;
                        let n = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
                        let hover = Msg::new(if st.left_damaged > 0 {
                            "nav.watch.hint-damaged"
                        } else {
                            "nav.watch.hint"
                        })
                        .num(
                            "watches",
                            n(u64::try_from(st.os_watches).unwrap_or(u64::MAX)),
                        )
                        .num("pending", n(u64::try_from(st.pending).unwrap_or(u64::MAX)))
                        .num("indexed", n(st.indexed))
                        .num("missing", n(st.marked_missing))
                        .num("reconciles", n(st.reconciles))
                        .num("damaged", n(st.left_damaged))
                        .render();
                        let r = ui.checkbox(&mut on, t("nav.watch")).on_hover_text(hover);
                        id(ui, &r, "mf.nav.watch");
                        if r.changed() {
                            w.set_enabled(on);
                        }
                        if !st.note.is_empty() {
                            // the watcher's own note: inventoried for LOC-2
                            ui.small(st.note);
                        } else if st.pending > 0 {
                            ui.small(
                                Msg::new("nav.watch.pending")
                                    .num("n", n(u64::try_from(st.pending).unwrap_or(u64::MAX)))
                                    .render(),
                            );
                        }
                    }
                });
                id(ui, &more.response, "mf.nav.more");
                ui.add_space(4.0);
                ui.selectable_value(&mut self.list_mode, true, t("nav.view.list"));
                ui.selectable_value(&mut self.list_mode, false, t("nav.view.grid"));
                ui.add_space(4.0);
                let short = match (self.sort, self.desc) {
                    (SortKey::Date, true) => t("lib.sort.newest"),
                    (SortKey::Date, false) => t("lib.sort.oldest"),
                    (k, _) => sort_name(k),
                };
                let sort_box = egui::ComboBox::from_id_salt("sort")
                    .selected_text(short)
                    .show_ui(ui, |ui| {
                        for k in [
                            SortKey::Date,
                            SortKey::Modified,
                            SortKey::Name,
                            SortKey::Game,
                            SortKey::Size,
                            SortKey::Duration,
                            SortKey::Resolution,
                            SortKey::Fps,
                            SortKey::Codec,
                        ] {
                            changed |= ui
                                .selectable_value(&mut self.sort, k, sort_name(k))
                                .changed();
                        }
                    });
                id(ui, &sort_box.response, "mf.nav.sort");
                ui.add_space(4.0);
                let active = self.filters_active();
                let label = if active > 0 {
                    Msg::new("nav.filters.active")
                        .num("n", i64::try_from(active).unwrap_or(i64::MAX))
                        .render()
                } else {
                    t("nav.filters")
                };
                let r = ui
                    .selectable_label(self.filters_open || active > 0, label)
                    .on_hover_text(t("nav.filters.hint"));
                id(ui, &r, "mf.nav.filters");
                if r.clicked() {
                    self.filters_open = !self.filters_open;
                }
                ui.add_space(4.0);
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text(t("nav.search.hint"))
                        .desired_width(if narrow { 150.0 } else { 280.0 }),
                );
                // the field is named for assistive technology by its (translated) hint; there is no separate visible label
                let name = t("nav.search");
                ui.ctx().accesskit_node_builder(r.id, |n| {
                    n.set_label(name.trim_end_matches(':').to_string())
                });
                id(ui, &r, "mf.nav.search");
                changed |= r.changed();
            });
        });
        ui.add_space(4.0);
        let st = self.lib.status();
        #[cfg(test)]
        let st = self.status_for_test.clone().unwrap_or(st);
        // Row 2: what the list shows, how many results, a running scan, grouping, ticking, refresh
        ui.horizontal(|ui| {
            let results = Msg::new("lib.results").num("n", self.total).render();
            let title = self.views.describe(&self.folders);
            if st.scanning.is_some() {
                // a running scan needs room beside the buttons: a title too long for the rest is cut (in full in its hint)
                let wide = |s: &str| {
                    ui.painter()
                        .layout_no_wrap(s.into(), egui::TextStyle::Body.resolve(ui.style()), GREY)
                        .size()
                        .x
                };
                let gap = ui.spacing().item_spacing.x;
                let button = 2.0 * ui.spacing().button_padding.x + gap;
                let taken: f32 = ["nav.refresh", "lib.select", "lib.group", "scan.cancel"]
                    .iter()
                    .map(|k| wide(&t(k)) + button)
                    .sum();
                let room = ui.available_width() - taken - wide(&results) - 2.0 * gap - 40.0;
                let mut job = egui::text::LayoutJob::simple(
                    title,
                    egui::FontId::proportional(19.0),
                    crate::theme::TEXT,
                    room.max(0.0),
                );
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                let galley = ui.painter().layout_job(job);
                ui.label(galley);
            } else {
                ui.label(
                    egui::RichText::new(title)
                        .strong()
                        .size(19.0)
                        .color(crate::theme::TEXT),
                );
            }
            ui.colored_label(GREY, results);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = ui
                    .button(t("nav.refresh"))
                    .on_hover_text(t("nav.refresh.hint"));
                id(ui, &r, "mf.nav.refresh");
                if r.clicked() {
                    self.lib.send(Cmd::ScanAll);
                }
                if self.total > 0
                    && ui
                        .button(t("lib.select"))
                        .on_hover_text("Zaznacza klipy z wczytanych stron listy (do 5000), aby działać na nich zbiorczo. Ctrl+A. Esc czyści zaznaczenie.")
                        .clicked()
                {
                    self.select_loaded();
                }
                let group_menu = ui.menu_button(t("lib.group"), |ui| {
                    for (g, text, tip) in [
                        (None, "nav.group.none", "nav.group.none-hint"),
                        (Some(GroupBy::Game), "nav.group.game", "nav.group.game-hint"),
                        (
                            Some(GroupBy::Month),
                            "nav.group.month",
                            "nav.group.month-hint",
                        ),
                        (
                            Some(GroupBy::Folder),
                            "nav.group.folder",
                            "nav.group.folder-hint",
                        ),
                    ] {
                        if ui
                            .selectable_label(self.org.group_by == g, t(text))
                            .on_hover_text(t(tip))
                            .clicked()
                        {
                            self.org.group_by = g;
                            changed = true;
                            ui.close();
                        }
                    }
                });
                id(ui, &group_menu.response, "mf.nav.group");
                // a running scan is told in the free part of this row: a row of its own came and went with every scan and moved the whole view
                if let Some((_, name)) = &st.scanning {
                    if ui.small_button(t("scan.cancel")).clicked() {
                        self.lib.cancel_scan();
                    }
                    let p = &st.progress;
                    let n = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
                    let text = Msg::new("scan.running")
                        .text("name", clip_chars(name, 30))
                        .num("files", n(p.files_seen))
                        .num("new", n(p.new))
                        .num("changed", n(p.changed))
                        .num("same", n(p.unchanged))
                        .render();
                    ui.add(egui::Label::new(text).truncate());
                }
            });
        });
        // what limits the results, and the way back
        let searching = !self.search.trim().is_empty();
        let active = self.filters_active();
        if searching || active > 0 {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(crate::theme::WARNING, t("lib.limits"));
                if searching {
                    ui.label(format!("„{}”", clip_chars(self.search.trim(), 30)));
                }
                if active > 0 {
                    ui.label(
                        Msg::new("nav.filters.active")
                            .num("n", i64::try_from(active).unwrap_or(i64::MAX))
                            .render(),
                    );
                }
                if ui.small_button(t("lib.clear-all")).clicked() {
                    self.search.clear();
                    self.clear_filters();
                    changed = true;
                }
            });
        }
        if self.filters_open {
            ui.horizontal_wrapped(|ui| {
                let game_text = match &self.game_sel {
                    GameFilter::Any => t("fl.all-games"),
                    GameFilter::NoGame => t("fl.no-game"),
                    GameFilter::Named(n) => clip_chars(n, 24),
                };
                egui::ComboBox::from_id_salt("game")
                    .selected_text(game_text)
                    .show_ui(ui, |ui| {
                        changed |= ui
                            .selectable_value(
                                &mut self.game_sel,
                                GameFilter::Any,
                                t("fl.all-games"),
                            )
                            .changed();
                        for (g, n) in &self.games {
                            let (val, text) = match g {
                                Some(name) => {
                                    (GameFilter::Named(name.clone()), format!("{name} ({n})"))
                                }
                                None => (GameFilter::NoGame, format!("{} ({n})", t("fl.no-game"))),
                            };
                            changed |= ui.selectable_value(&mut self.game_sel, val, text).changed();
                        }
                    });
                changed |= ui
                    .add(egui::Slider::new(&mut self.min_mib, 0..=2000).text("min MiB"))
                    .changed();
                let presets = [
                    t("fl.date.any"),
                    t("fl.date.7"),
                    t("fl.date.30"),
                    t("fl.date.year"),
                ];
                let before = self.date_preset;
                egui::ComboBox::from_id_salt("date")
                    .selected_text(presets[self.date_preset].clone())
                    .show_ui(ui, |ui| {
                        for (i, p) in presets.iter().enumerate() {
                            ui.selectable_value(&mut self.date_preset, i, p.as_str());
                        }
                    });
                if before != self.date_preset {
                    let days = [0i64, 7, 30, 365][self.date_preset];
                    self.date_from =
                        (days > 0).then(|| library::paths::now_ms() - days * 86_400_000);
                    changed = true;
                }
                changed |= ui
                    .checkbox(&mut self.only_avail, t("fl.only-avail"))
                    .changed();
                changed |= ui
                    .checkbox(&mut self.views.fav_only, t("fl.only-fav"))
                    .changed();
                if self.filters_active() > 0 && ui.button(t("fl.clear")).clicked() {
                    self.clear_filters();
                    changed = true;
                }
                ui.separator();
                self.org.thresholds(ui);
            });
        }
        if changed {
            self.apply_inputs();
        }
        if st.last_error.is_some() || st.last_info.is_some() || self.org.message.is_some() {
            ui.horizontal_wrapped(|ui| {
                if let Some(e) = &st.last_error {
                    ui.colored_label(crate::theme::ERROR, clip_chars(e, 100));
                } else if let Some(m) = &st.last_info {
                    ui.colored_label(crate::theme::SUCCESS, clip_chars(m, 100));
                }
                if let Some(m) = &self.org.message {
                    ui.colored_label(crate::theme::WARNING, clip_chars(m, 100));
                }
            });
        }
        ui.add_space(4.0);
    }

    /// Number of advanced filters that differ from the defaults (the search text and the sort order are not counted: they are always visible).
    fn filters_active(&self) -> usize {
        usize::from(self.game_sel != GameFilter::Any)
            + usize::from(self.min_mib > 0)
            + usize::from(self.date_preset > 0)
            + usize::from(self.only_avail)
            + usize::from(self.views.fav_only)
    }

    /// Restores the advanced filters to their defaults (nothing is deleted; only the view changes).
    fn clear_filters(&mut self) {
        self.game_sel = GameFilter::Any;
        self.min_mib = 0;
        self.date_preset = 0;
        self.date_from = None;
        self.only_avail = false;
        self.views.fav_only = false;
    }

    fn folder_panel(&mut self, ui: &mut egui::Ui) {
        let folders = self.folders.clone();
        let mut remove: Option<i64> = None;
        let mut changed = false;
        let mut apply: Option<ViewSpec> = None;
        let cur = self.current_spec("");
        let saved = self.views.saved.clone();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::CollapsingHeader::new(t("sb.library"))
                    .default_open(true)
                    .show(ui, |ui| self.org.library_section(ui));
                egui::CollapsingHeader::new(t("sb.folders"))
                    .default_open(true)
                    .show(ui, |ui| {
                        changed = self.views.folder_list(ui, &folders, |ui, f, only| {
                            let mut pick_only = false;
                            ui.horizontal_wrapped(|ui| {
                                pick_only = ui
                                    .selectable_label(only, t("sb.only"))
                                    .on_hover_text(format!("{}\n{}", f.path, t("sb.only.hint")))
                                    .clicked();
                                let state = f.state.label();
                                ui.colored_label(
                                    GREY,
                                    match state {
                                        "available" => t("sb.state.available"),
                                        "offline" => t("sb.state.offline"),
                                        other => other.to_string(),
                                    },
                                );
                                let menu = ui.menu_button(t("sb.folder-options"), |ui| {
                                    let scan = ui.button(t("sb.scan"));
                                    stable_id(ui, &scan, &format!("mf.lib.folder-scan.{}", f.id));
                                    if scan.clicked() {
                                        self.lib.send(Cmd::ScanFolder(f.id));
                                        ui.close();
                                    }
                                    if self.confirm_remove == Some(f.id) {
                                        let ok = ui.button(t("sb.remove.confirm"));
                                        stable_id(
                                            ui,
                                            &ok,
                                            &format!("mf.lib.folder-remove-confirm.{}", f.id),
                                        );
                                        if ok.clicked() {
                                            remove = Some(f.id);
                                            ui.close();
                                        }
                                    } else {
                                        let rm = ui
                                            .button(t("sb.remove"))
                                            .on_hover_text(t("sb.remove.hint"));
                                        stable_id(
                                            ui,
                                            &rm,
                                            &format!("mf.lib.folder-remove.{}", f.id),
                                        );
                                        if rm.clicked() {
                                            self.confirm_remove = Some(f.id);
                                        }
                                    }
                                    if let Some(r) = &f.last_scan_result {
                                        ui.colored_label(GREY, scan_result_text(r));
                                    }
                                });
                                stable_id(
                                    ui,
                                    &menu.response,
                                    &format!("mf.lib.folder-menu.{}", f.id),
                                );
                            });
                            scan_result_slot(ui, f.last_scan_result.as_deref());
                            pick_only
                        });
                        ui.separator();
                        egui::CollapsingHeader::new(t("sb.add-folder"))
.id_salt("add-folder")
.default_open(false)
.open(std::mem::take(&mut self.add_open).then_some(true))
.show(ui, |ui| {
                    ui.label(t("sb.add-folder.label"));
                    ui.checkbox(&mut self.add_recursive, t("sb.subfolders"));
                    let dialog_open = self.picker.is_some();
                    if ui
                        .add_enabled(!dialog_open, egui::Button::new(t("sb.pick")))
                        .on_hover_text(t("sb.pick.hint"))
                        .clicked()
                    {
                        self.picker = Some(crate::winshell::pick_folder(None));
                    }
                    if let Some(rx) = &self.picker {
                        match rx.try_recv() {
                            Ok(crate::winshell::Picked::Folder(path)) => {
                                self.picker = None;
                                if self.replay.folder_conflict(&path) {
                                    // L-324: the private Instant Replay buffer is never a library folder
                                    self.notice = Some(t("rp.folder-conflict"));
                                } else {
                                    self.lib.send(Cmd::AddFolder {
                                        path,
                                        recursive: self.add_recursive,
                                    });
                                }
                            }
                            Ok(crate::winshell::Picked::Cancelled) => self.picker = None,
                            Ok(crate::winshell::Picked::Failed(e)) => {
                                self.picker = None;
                                self.notice = Some(format!("Okno wyboru folderu: {e}"));
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                ui.ctx().request_repaint_after(Duration::from_millis(100));
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.picker = None,
                        }
                    }
                    ui.add_space(2.0);
                    ui.label(t("sb.or-path"));
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.add_path)
                            .hint_text(r"D:\Klipy")
                            .desired_width(f32::INFINITY),
                    );
                    stable_id(ui, &field, "mf.lib.add-path");
                    let add = ui.button(t("sb.add-go"));
                    stable_id(ui, &add, "mf.lib.add-go");
                    if add.clicked() && !self.add_path.trim().is_empty() {
                        let path = PathBuf::from(self.add_path.trim());
                        if self.replay.folder_conflict(&path) {
                            self.notice = Some(t("rp.folder-conflict"));
                        } else {
                            self.lib.send(Cmd::AddFolder {
                                path,
                                recursive: self.add_recursive,
                            });
                            #[cfg(test)]
                            {
                                self.adds_for_test += 1;
                            }
                        }
                        self.add_path.clear();
                    }
                    ui.separator();
                    ui.label(t("sb.appdata"));
                    ui.colored_label(
                        GREY,
                        clip_chars(&self.args.dirs.root.display().to_string(), 44),
                    )
                    .on_hover_text(self.args.dirs.root.display().to_string());
                    if ui
                        .small_button(t("sb.clear-thumbs"))
                        .on_hover_text(
                            t("sb.clear-thumbs.hint"),
                        )
                        .clicked()
                    {
                        let (files, bytes) = self.thumbs.cache().clear();
                        self.notice = Some(format!(
                            "Wyczyszczono pamięć podręczną miniatur: {files} plików, {:.1} MiB.",
                            bytes as f64 / 1_048_576.0
                        ));
                    }
                    });
                    });
                egui::CollapsingHeader::new(t("sb.saved"))
                    .default_open(true)
                    .show(ui, |ui| {
                        apply = self.views.views_section(ui, || cur.clone());
                        ui.separator();
                        self.org.smart_section(ui, &saved);
                    });
                egui::CollapsingHeader::new(t("sb.manual"))
                    .default_open(true)
                    .show(ui, |ui| self.org.collections_section(ui));
                egui::CollapsingHeader::new(t("sb.tags"))
                    .default_open(true)
                    .show(ui, |ui| self.org.tags_section(ui, &saved));
                // room under the last entry so that it can be scrolled fully into view
                ui.add_space(28.0);
            });
        if let Some(id) = remove {
            self.lib.send(Cmd::RemoveFolder(id));
            self.confirm_remove = None;
            self.views.folder_removed(id);
            changed = true;
        }
        if let Some(spec) = apply {
            self.apply_spec(&spec);
        } else if changed {
            self.views.missing = 0;
            self.apply_inputs();
        }
    }

    fn grid(&mut self, ui: &mut egui::Ui) {
        let avail_w = ui.available_width();
        self.review.grid_rect = (ui.max_rect().min.x, ui.max_rect().width());
        if self.total == 0 && self.shown_gen > 0 {
            // an empty list always says why (nothing ticked, a filter, an empty folder): never a blank area
            self.cards_drawn = 0;
            self.visible_with_data = 0;
            self.visible_wanting = 0;
            ui.add_space(40.0);
            let mut clear = false;
            ui.vertical_centered(|ui| {
                if let Some(e) = &self.org.rule_error {
                    ui.heading("Reguła tej kolekcji jest nieczytelna");
                    ui.label(clip_chars(e, 160));
                    ui.label("Lista jest celowo pusta (reguła nie jest pomijana). Edytuj kolekcję albo wybierz inny widok; nic nie zostało usunięte.");
                } else if let Some(d) = self.org.dangling() {
                    ui.heading("Reguła odwołuje się do usuniętego elementu");
                    ui.label(d.to_string());
                    ui.label("Lista jest celowo pusta (nie pokazujemy więcej klipów, niż reguła pierwotnie dopuszczała). Wybierz „Edytuj regułę…” i popraw ją.");
                } else if self.folders.is_empty() {
                    ui.heading(t("empty.title"));
                    ui.label(t("empty.text"));
                    ui.add_space(8.0);
                    let r = ui.add(crate::theme::primary_button(t("empty.add")));
                    stable_id(ui, &r, "mf.lib.empty-add");
                    if r.clicked() {
                        self.add_open = true;
                        self.nav_open = true;
                    }
                } else if !self.search.trim().is_empty() || self.filters_active() > 0 {
                    ui.heading(t("empty.noresults"));
                    if !self.search.trim().is_empty() {
                        ui.label(Msg::new("empty.nomatch").text("text", clip_chars(self.search.trim(), 40)).render());
                    }
                    ui.label(t("empty.filters"));
                    if ui.button(t("empty.clear")).clicked() {
                        clear = true;
                    }
                } else if !self.views.all && self.views.checked.is_empty() {
                    ui.heading("Brak zaznaczonego folderu");
                    ui.label("Zaznacz folder po lewej albo wybierz „Wszystkie foldery”.");
                } else if let Some(src) = self.org.source_name(&self.views.saved) {
                    ui.heading("Brak klipów w tym widoku");
                    ui.label(format!("Widok: {src}"));
                    ui.label(match self.org.source {
                        Source::Tag(_) => "Żaden klip nie ma tego tagu (w wybranych folderach). Dodaj tag w panelu szczegółów.",
                        Source::Collection(_) => "Kolekcja jest pusta (w wybranych folderach). Zaznacz klipy i wybierz „Kolekcja…”.",
                        _ => "Żaden klip nie spełnia teraz tego widoku. Widok aktualizuje się sam, gdy pojawią się pasujące klipy.",
                    });
                    ui.label("Nic nie zostało usunięte. Wybierz „Wszystkie klipy” w sekcji Biblioteka, aby wrócić.");
                } else {
                    ui.heading("Brak klipów w tym widoku");
                    ui.label(format!("Widok: {}", self.views.describe(&self.folders)));
                    ui.label("Zmień folder; nic nie zostało usunięte.");
                }
            });
            if clear {
                self.search.clear();
                self.clear_filters();
                self.apply_inputs();
            }
            return;
        }
        let (cols, item_w, item_h) = if self.list_mode {
            (1usize, avail_w, ROW_H)
        } else {
            let ideal = if avail_w >= SMALL_WINDOW_W {
                CARD_IDEAL_W
            } else {
                CARD_IDEAL_W_SMALL
            };
            let cols = ((avail_w / ideal).round() as usize).max(1);
            let w = avail_w / cols as f32;
            (
                cols,
                w,
                (w - CARD_GAP) * 9.0 / 16.0 + CARD_TEXT_H + CARD_GAP,
            )
        };
        self.grid_cols = cols;
        self.grid_item_h = item_h;
        let total = self.total.max(0);
        // grouping: valid only while the group counts belong to the list that is shown (their sum is the number of clips)
        let group_by = self
            .query
            .group_by
            .filter(|_| self.org.groups.iter().map(|g| g.clips).sum::<i64>() == total && total > 0);
        let gcode = group_by.map_or(0, group_code);
        let (slots, total_h) = if group_by.is_some() {
            let collapsed = &self.org.collapsed;
            let (sl, h) = crate::org_ui::layout_groups(
                &self.org.groups,
                |k| collapsed.contains(&(gcode, k.to_string())),
                cols,
                GROUP_H,
                item_h,
            );
            (Some(sl), h)
        } else {
            (None, (total as usize).div_ceil(cols) as f32 * item_h)
        };
        let rows = (total as usize).div_ceil(cols);

        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(y) = self.scroll_set.take() {
            area = area.vertical_scroll_offset(y);
        }
        let (pages, textures, failed) = (&self.pages, &self.textures, &self.failed);
        let multi = &self.org.multi;
        let groups = &self.org.groups;
        let collapsed_set = &self.org.collapsed;
        let mut toggled: Option<String> = None;
        let (selected_id, frame_no, list_mode) = (
            self.selected.as_ref().map(|r| r.id),
            self.frames_total,
            self.list_mode,
        );
        let mut drawn = 0usize;
        let mut with_data = 0usize;
        let mut decodable = 0usize;
        let mut needed: BTreeSet<i64> = BTreeSet::new();
        let mut wants: Vec<(i64, String, i64, Option<i64>, PathBuf)> = Vec::new();
        let mut clicked: Option<(i64, bool, egui::Modifiers)> = None;
        let (mut first_idx, mut last_idx) = (i64::MAX, 0i64);
        let out = area.show_viewport(ui, |ui, viewport| {
            ui.set_height(total_h);
            let origin = ui.min_rect().min;
            let painter = ui.painter().clone();
            // the visible rows as (top y, first list index, clips in the row); headers as (top y, group index)
            let mut vrows: Vec<(f32, i64, usize)> = Vec::new();
            let mut heads: Vec<(f32, usize)> = Vec::new();
            if let Some(sl) = &slots {
                for s in &sl[crate::org_ui::first_visible_slot(sl, viewport.min.y)..] {
                    if s.y > viewport.max.y {
                        break;
                    }
                    heads.push((s.y, s.group));
                    let base = s.y + GROUP_H;
                    let r0 = (((viewport.min.y - base) / item_h).floor().max(0.0) as usize)
                        .saturating_sub(1);
                    let r1 = ((((viewport.max.y - base) / item_h).ceil().max(0.0) as usize) + 1)
                        .min(s.rows);
                    for r in r0..r1 {
                        let off = (r * cols) as i64;
                        let n = (s.count - off).clamp(0, cols as i64) as usize;
                        vrows.push((base + r as f32 * item_h, s.start + off, n));
                    }
                }
            } else {
                let first = ((viewport.min.y / item_h).floor().max(0.0) as usize).saturating_sub(1);
                let last = (((viewport.max.y / item_h).ceil() as usize) + 1).min(rows);
                for row in first..last {
                    let off = (row * cols) as i64;
                    vrows.push((
                        row as f32 * item_h,
                        off,
                        (total - off).clamp(0, cols as i64) as usize,
                    ));
                }
            }
            for (gy, gi) in heads {
                let Some(g) = groups.get(gi) else { continue };
                let rect = Rect::from_min_size(
                    origin + Vec2::new(0.0, gy),
                    Vec2::new(avail_w - 6.0, GROUP_H - 4.0),
                );
                let closed = collapsed_set.contains(&(gcode, g.key.clone()));
                let name = if g.label.is_empty() {
                    match group_by {
                        Some(GroupBy::Game) => "Bez gry",
                        Some(GroupBy::Month) => "Bez daty",
                        _ => "(bez nazwy)",
                    }
                } else {
                    g.label.as_str()
                };
                painter.rect_filled(rect, 4.0, crate::theme::BG_WIDGET);
                painter.text(
                    rect.left_center() + Vec2::new(8.0, 0.0),
                    Align2::LEFT_CENTER,
                    format!(
                        "{} {} ({})",
                        if closed { "+" } else { "-" },
                        clip_chars(name, 60),
                        g.clips
                    ),
                    FontId::proportional(14.0),
                    crate::theme::TEXT,
                );
                let r = ui.interact(
                    rect,
                    ui.make_persistent_id(("grp", gcode, &g.key)),
                    Sense::click(),
                );
                if r.clicked() {
                    toggled = Some(g.key.clone());
                }
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        true,
                        format!("Grupa {} ({})", clip_chars(name, 40), g.clips),
                    )
                });
                r.on_hover_text("Kliknij, aby zwinąć lub rozwinąć grupę (klipy nie są usuwane)");
            }
            for (row_y, row_start, n_in_row) in vrows {
                for col in 0..n_in_row {
                    let idx = row_start + col as i64;
                    if idx >= total {
                        break;
                    }
                    let gap = if list_mode { 6.0 } else { CARD_GAP };
                    let rect = Rect::from_min_size(
                        origin + Vec2::new(col as f32 * item_w, row_y),
                        Vec2::new(item_w - gap, item_h - gap),
                    );
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    drawn += 1;
                    first_idx = first_idx.min(idx);
                    last_idx = last_idx.max(idx);
                    let page = idx / PAGE;
                    let Some(clip) = pages.get(&page).and_then(|p| p.get((idx % PAGE) as usize))
                    else {
                        needed.insert(page);
                        painter.rect_filled(rect, 4.0, crate::theme::BG_INPUT);
                        continue;
                    };
                    with_data += 1;
                    let tex = textures
                        .get(&clip.id)
                        .filter(|t| t.size == clip.size_bytes && t.modified == clip.modified_ms);
                    if let Some(t) = tex {
                        t.last_used.set(frame_no);
                    }
                    let reason = failed
                        .get(&clip.id)
                        .map(|_| "brak podglądu")
                        .or_else(|| placeholder_reason(clip));
                    if reason.is_none() {
                        decodable += 1;
                    }
                    if tex.is_none() && reason.is_none() {
                        wants.push((
                            clip.id,
                            clip.uid.clone(),
                            clip.size_bytes,
                            clip.modified_ms,
                            PathBuf::from(&clip.path),
                        ));
                    }
                    paint_item(
                        &painter,
                        rect,
                        clip,
                        tex,
                        reason,
                        selected_id == Some(clip.id) || multi.contains(&clip.id),
                        list_mode,
                    );
                    let resp = ui.interact(
                        rect,
                        ui.make_persistent_id(("item", clip.id)),
                        Sense::click(),
                    );
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, &clip.file_name)
                    });
                    if resp.clicked() || resp.double_clicked() {
                        clicked = Some((idx, resp.double_clicked(), ui.input(|i| i.modifiers)));
                    }
                }
            }
        });
        self.scroll_y = out.state.clamped_offset().y;
        self.content_h = total_h;
        self.viewport_h = out.inner_rect.height();
        self.cards_drawn = drawn;
        self.visible_with_data = with_data;
        self.visible_decodable = decodable;
        self.visible_wanting = wants.len();
        if drawn > 0 {
            self.first_idx = first_idx;
            self.last_idx = last_idx;
        }
        // missing pages: only while the shown data belongs to the current question (otherwise the answer would be for the wrong query)
        if self.shown_gen == self.gen_no && !needed.is_empty() {
            let missing: Vec<(i64, i64)> = needed
                .into_iter()
                .filter(|p| !self.pending.contains(p))
                .map(|p| (p * PAGE, PAGE))
                .collect();
            if !missing.is_empty() {
                for (off, _) in &missing {
                    self.pending.insert(off / PAGE);
                }
                self.q.submit(QueryRequest {
                    generation: self.gen_no,
                    query: Arc::new(self.shown_query.clone()),
                    pages: missing,
                    want_count: false,
                    want_facets: false,
                    ..QueryRequest::default()
                });
            }
        }
        for p in (self.first_idx / PAGE)..=(self.last_idx / PAGE) {
            if self.pages.contains_key(&p) {
                self.touch_page(p);
            }
        }
        // thumbnails: the visible cards, top-left first; the service cancels whatever is no longer in this list
        if !self.args.no_thumbs {
            let list: Vec<ThumbWant> = wants
                .into_iter()
                .map(|(id, uid, size, modified, path)| ThumbWant {
                    id,
                    key: thumb_key(&uid, size, modified),
                    path,
                })
                .collect();
            let sig: Vec<String> = list.iter().map(|w| w.key.clone()).collect();
            if sig != self.last_wants {
                self.thumbs.want(&list);
                self.last_wants = sig;
            }
        }
        if let Some(k) = toggled {
            let key = (gcode, k);
            if !self.org.collapsed.remove(&key) {
                self.org.collapsed.insert(key);
            }
        }
        if let Some((idx, dbl, mods)) = clicked
            && let Some(row) = self.row(idx).cloned()
        {
            if mods.command {
                // Ctrl+click: add or remove one clip; the clip selected before stays in the set
                // (only when it is in the list that is shown and drawn: a clip of another list must not be acted on unseen)
                if self.org.multi.is_empty()
                    && let Some(cur) = self.selected.as_ref().map(|r| r.id)
                    && let Some(ci) = self.loaded_index_of(cur)
                    && !self
                        .hidden_ranges()
                        .iter()
                        .any(|(a, b)| (*a..*b).contains(&ci))
                {
                    self.org.multi.insert(cur);
                }
                self.org.toggle(row.id);
                self.org.anchor = Some(idx);
                self.org.anchor_id = Some(row.id);
                self.select(&row);
            } else if mods.shift {
                // Shift+click: the loaded clips between the last click and this one
                // (the anchor counts only while the same clip is still at its index; collapsed groups are skipped)
                let from = self
                    .org
                    .anchor
                    .filter(|a| self.row(*a).map(|r| r.id) == self.org.anchor_id)
                    .unwrap_or(idx);
                let (lo, hi) = (from.min(idx), from.max(idx));
                let hidden = self.hidden_ranges();
                let ids: Vec<i64> = (lo..=hi)
                    .filter(|i| i - lo < 5000)
                    .filter(|i| !hidden.iter().any(|(a, b)| (*a..*b).contains(i)))
                    .filter_map(|i| self.row(i).map(|r| r.id))
                    .collect();
                self.org.add_range(ids);
                self.select(&row);
            } else {
                self.org.clear_selection();
                self.org.anchor = Some(idx);
                self.org.anchor_id = Some(row.id);
                self.select(&row);
                if dbl {
                    self.open_selected();
                }
            }
        }
    }

    /// Every texture an own part of the application holds (the logo, the preview frame, the thumbnails, the About window, the editor tiles, the window
    /// previews): the provenance gate of the evidence images accepts no other texture than these and the font atlas.
    #[cfg(test)]
    pub(crate) fn owned_texture_ids_for_test(&self) -> Vec<egui::TextureId> {
        let mut v: Vec<egui::TextureId> = Vec::new();
        v.extend(self.brand.iter().map(egui::TextureHandle::id));
        v.extend(self.preview.iter().map(egui::TextureHandle::id));
        v.extend(self.textures.values().map(|t| t.handle.id()));
        v.extend(self.about.texture_ids_for_test());
        v.extend(self.editor.texture_ids_for_test());
        v.extend(self.recorder.texture_ids_for_test());
        v
    }

    /// The folders the library reads (source of every thumbnail and clip name on screen).
    #[cfg(test)]
    pub(crate) fn library_roots_for_test(&self) -> Vec<String> {
        self.folders.iter().map(|f| f.path.clone()).collect()
    }

    // ---- measurement -------------------------------------------------------------------------------------------------------------------------

    fn mem_json(&self, label: &'static str) -> Json {
        let p = MemPoint::capture(label);
        let (queued, in_flight, ready) = self.thumbs.load();
        let cache = self.thumbs.cache();
        let mut j = match p.json() {
            Json::Obj(v) => v,
            _ => Vec::new(),
        };
        let mut add = |k: &str, v: Json| j.push((k.to_string(), v));
        add(
            "rows_cached",
            Json::UInt(self.pages.values().map(Vec::len).sum::<usize>() as u64),
        );
        add("clips_in_view", Json::UInt(self.total.max(0) as u64));
        add("textures", Json::UInt(self.textures.len() as u64));
        add(
            "texture_mib",
            Json::Num(self.tex_bytes as f64 / 1_048_576.0),
        );
        add(
            "thumb_disk_cache_mib",
            Json::Num(cache.total_bytes() as f64 / 1_048_576.0),
        );
        add("thumb_disk_cache_items", Json::UInt(cache.len() as u64));
        add(
            "thumb_queued_in_flight_ready",
            Json::str(format!("{queued}/{in_flight}/{ready}")),
        );
        add("player_thread_started", Json::Bool(self.video.started()));
        add(
            "redecoded_present_at_open",
            Json::UInt(
                self.thumbs
                    .stats()
                    .redecoded_present_at_open
                    .load(std::sync::atomic::Ordering::Relaxed),
            ),
        );
        add(
            "thumbnails_decoded_so_far",
            Json::UInt(
                self.thumbs
                    .stats()
                    .generated
                    .load(std::sync::atomic::Ordering::Relaxed),
            ),
        );
        Json::Obj(j)
    }

    fn rec_begin(&mut self) {
        self.rec = Rec {
            on: true,
            ..Rec::default()
        };
    }

    fn rec_end(&mut self) -> Json {
        self.rec.on = false;
        let over = |v: &[f64], lim: f64| Json::UInt(v.iter().filter(|x| **x > lim).count() as u64);
        let iv = &self.rec.intervals;
        Json::obj([
            ("frames", Json::UInt(iv.len() as u64 + 1)),
            ("frame_interval_ms", stats(iv)),
            ("ui_cpu_ms", stats(&self.rec.cpu)),
            ("intervals_over_20ms", over(iv, 20.0)),
            ("intervals_over_33ms", over(iv, 33.4)),
            ("intervals_over_50ms", over(iv, 50.0)),
            ("intervals_over_100ms", over(iv, 100.0)),
            ("cards_drawn", stats(&self.rec.cards)),
        ])
    }

    fn thumb_snapshot(&self) -> [u64; 6] {
        use std::sync::atomic::Ordering::Relaxed;
        let s = self.thumbs.stats();
        [
            s.generated.load(Relaxed),
            s.cache_hits.load(Relaxed),
            s.failed.load(Relaxed),
            s.cancelled_in_queue.load(Relaxed),
            s.stale_results.load(Relaxed),
            s.overflow.load(Relaxed),
        ]
    }

    fn thumb_delta(&self, since: [u64; 6]) -> Json {
        let now = self.thumb_snapshot();
        let d = |i: usize| Json::UInt(now[i].saturating_sub(since[i]));
        Json::obj([
            ("generated", d(0)),
            ("disk_cache_hits", d(1)),
            ("failed", d(2)),
            ("cancelled_in_queue", d(3)),
            ("stale_results_dropped", d(4)),
            ("queue_overflow_dropped", d(5)),
            (
                "max_in_flight_ever",
                Json::UInt(
                    self.thumbs
                        .stats()
                        .max_in_flight
                        .load(std::sync::atomic::Ordering::Relaxed),
                ),
            ),
            ("textures_evicted_total", Json::UInt(self.tex_evicted)),
        ])
    }

    fn build_bench(&mut self) {
        let Some(kind) = self.args.bench.clone() else {
            return;
        };
        let idle = self.args.idle_secs;
        self.bench.rng = self.args.seed | 1;
        if kind == "scroll" {
            // LIB-14R: several scroll passes while thumbnails are still being generated, then idle
            const PASS: [&str; 8] = [
                "pass1", "pass2", "pass3", "pass4", "pass5", "pass6", "pass7", "pass8",
            ];
            const AFTER: [&str; 8] = [
                "after_scroll_pass1",
                "after_scroll_pass2",
                "after_scroll_pass3",
                "after_scroll_pass4",
                "after_scroll_pass5",
                "after_scroll_pass6",
                "after_scroll_pass7",
                "after_scroll_pass8",
            ];
            // the visible thumbnails first (their time is LIB-24), then the passes while the rest of the library is still being generated
            let mut steps = VecDeque::from([
                Step::WaitFirstPage,
                Step::Mem("first_page_shown"),
                Step::SeekDecodable,
                Step::WaitThumbsSettled,
                Step::Mem("visible_thumbnails_ready"),
            ]);
            for i in 0..self.args.scroll_passes.clamp(1, PASS.len()) {
                steps.push_back(Step::Scroll(PASS[i]));
                steps.push_back(Step::Mem(AFTER[i]));
            }
            steps.push_back(Step::Idle(idle));
            steps.push_back(Step::Mem("idle_end"));
            self.bench.steps = steps;
            return;
        }
        if kind == "seekseries" {
            self.bench.steps = VecDeque::from([
                Step::WaitFirstPage,
                Step::Mem("seek_series_start"),
                Step::SeekSeries,
                Step::Mem("seek_series_end"),
                Step::ShutdownVideo,
                Step::Mem("after_player_gone"),
            ]);
            return;
        }
        if kind != "full" {
            return;
        }
        self.bench.steps = VecDeque::from([
            Step::WaitFirstPage,
            Step::Mem("first_page_shown"),
            Step::WaitThumbsSettled,
            Step::Mem("visible_thumbnails_ready"),
            Step::Scroll("pass1"),
            Step::Mem("after_scroll_pass1"),
            Step::Scroll("pass2_repeat"),
            Step::Mem("after_scroll_pass2"),
            Step::Fling,
            Step::Mem("after_scrolling"),
            Step::Ops,
            Step::RestoreView,
            Step::Unsupported,
            Step::Play,
            Step::OpenLoop(8),
            Step::ShutdownVideo,
            Step::Mem("after_playback_player_gone"),
            Step::Idle(idle),
            Step::Mem("idle_end"),
        ]);
        let games: Vec<String> = self.games.iter().filter_map(|g| g.0.clone()).collect();
        let _ = games;
    }

    fn results_doc(&self, partial: bool) -> Json {
        let b = &self.bench;
        let meta = Json::obj([
            ("partial", Json::Bool(partial)),
            ("egui_eframe", Json::str("0.37.0")),
            (
                "bench",
                Json::str(self.args.bench.clone().unwrap_or_default()),
            ),
            (
                "thumb_mem_limit_mib",
                Json::UInt(self.args.thumb_mem_mib as u64),
            ),
            ("thumb_disk_limit_mib", Json::UInt(self.args.thumb_disk_mib)),
            ("page_rows", Json::UInt(PAGE as u64)),
            ("max_pages_cached", Json::UInt(MAX_PAGES as u64)),
            (
                "pixels_per_point_override",
                Json::Num(f64::from(self.args.ppp)),
            ),
            (
                "data_origin",
                Json::str(self.args.dirs.origin.label().to_string()),
            ),
            ("db_open_ms", Json::Num(self.db_open_ms)),
            ("clips_total_in_view", Json::UInt(self.total.max(0) as u64)),
            ("query_responses", Json::UInt(self.responses)),
            (
                "stale_query_responses_discarded",
                Json::UInt(self.stale_responses),
            ),
        ]);
        // own-process counters at the time the document is written (L-57: logical I/O of the whole run, CPU time) and the thumbnail totals
        let io = mf_harness::win::ProcessProbe::open(std::process::id())
            .ok()
            .and_then(|p| p.sample().ok());
        let totals = self.thumb_snapshot();
        let process_io = Json::obj([
            (
                "counter",
                Json::str(
                    "own-process logical I/O (includes file-cache hits), not physical disk traffic",
                ),
            ),
            (
                "cpu_time_ms",
                Json::opt(io.as_ref().and_then(|m| m.cpu_time_ms)),
            ),
            (
                "io_read_bytes",
                Json::opt(io.as_ref().and_then(|m| m.io_read_bytes).map(|v| v as f64)),
            ),
            (
                "io_read_ops",
                Json::opt(io.as_ref().and_then(|m| m.io_read_ops).map(|v| v as f64)),
            ),
            (
                "io_write_bytes",
                Json::opt(io.as_ref().and_then(|m| m.io_write_bytes).map(|v| v as f64)),
            ),
            ("thumbnails_generated_total", Json::UInt(totals[0])),
            ("thumbnail_disk_cache_hits_total", Json::UInt(totals[1])),
        ]);
        Json::obj([
            ("meta", meta),
            ("process_io", process_io),
            (
                "memory_inventory",
                Json::Arr(
                    self.mem
                        .iter()
                        .map(MemPoint::json)
                        .chain(b.mem.iter().cloned())
                        .collect(),
                ),
            ),
            ("steps", Json::Arr(b.results.clone())),
        ])
    }

    fn write_results(&self, partial: bool) {
        let text = self.results_doc(partial).pretty();
        match &self.args.out {
            Some(p) => {
                if let Err(e) = std::fs::write(p, &text) {
                    eprintln!("cannot write {}: {e}", p.display());
                }
            }
            None if !partial => println!("{text}"),
            None => {}
        }
    }

    /// Asks for a screenshot of this window (egui's own frame buffer, never the monitor) and writes it as PNG into `dir`.
    fn request_shot(&mut self, ctx: &egui::Context, dir: &std::path::Path, name: &str) {
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.review.shot_done = Some(Arc::clone(&done));
        let path = dir.join(format!("{name}.png"));
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
            egui::ScreenshotCallback::new(move |img| {
                let [w, h] = img.size;
                if let Err(e) = crate::png_out::write(&path, w as u32, h as u32, img.as_raw()) {
                    eprintln!("ui-review: cannot write a screenshot: {e}");
                }
                done.store(true, std::sync::atomic::Ordering::Release);
            }),
        ));
    }

    /// Screenshot requests of a scenario script (`--shot-dir DIR`): `DIR/<name>.req` becomes `DIR/<name>.png` (this window only).
    fn shot_tick(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.args.shot_dir.clone() else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(250));
        if self
            .shot_poll
            .is_some_and(|t| t.elapsed() < Duration::from_millis(250))
        {
            return;
        }
        self.shot_poll = Some(Instant::now());
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("req")
                && let Some(name) = p.file_stem().and_then(|x| x.to_str())
            {
                let name = name.to_string();
                if std::fs::remove_file(&p).is_ok() {
                    self.request_shot(ctx, &dir, &name);
                    return;
                }
            }
        }
    }

    /// The scripted UI review (`--ui-review DIR`): library grid, player with several tracks, muted track + seek, unsupported clip, small window.
    /// One step per condition, every wait is bounded; what was observed is printed, nothing is assumed.
    fn review_tick(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.args.ui_review.clone() else {
            return;
        };
        if self.review.step >= 99 {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(30));
        let now = Instant::now();
        let since = *self.review.since.get_or_insert(now);
        let waited = now.duration_since(since).as_secs_f64();
        let shot_pending = self
            .review
            .shot_done
            .as_ref()
            .is_some_and(|d| !d.load(std::sync::atomic::Ordering::Acquire));
        if shot_pending && waited < 10.0 {
            return;
        }
        let info = self.video.info();
        let next = |r: &mut Review, name: &str, msg: String| {
            r.log.push(format!("{name}: {msg}"));
            eprintln!("ui-review: {name}: {msg}");
            r.step += 1;
            r.since = Some(Instant::now());
            r.shot_done = None;
        };
        match self.review.step {
            0 => {
                let idle =
                    self.thumbs.load() == (0, 0, 0) && self.cards_drawn > 0 && self.total > 0;
                self.review.calm_frames = if idle { self.review.calm_frames + 1 } else { 0 };
                if self.review.calm_frames >= 15 || waited > 40.0 {
                    let msg = format!(
                        "cards on screen {}, clips {}, thumbnails idle {}",
                        self.cards_drawn,
                        self.total,
                        self.review.calm_frames >= 15
                    );
                    self.request_shot(ctx, &dir, "01-library-grid");
                    next(&mut self.review, "01-library-grid", msg);
                }
            }
            1 => {
                // open the first playable H.264 clip that has the most audio tracks among the first page
                let rows: Vec<ClipRow> = (0..self.total.min(PAGE))
                    .filter_map(|i| self.row(i).cloned())
                    .filter(|r| {
                        r.state == ClipState::Available && r.video_codec.as_deref() == Some("h264")
                    })
                    .collect();
                let best = rows
                    .iter()
                    .max_by_key(|r| r.audio_tracks.unwrap_or(0))
                    .cloned();
                if let Some(r) = best {
                    self.select(&r);
                    self.open_selected();
                    next(
                        &mut self.review,
                        "open",
                        format!(
                            "clip with {} audio track(s) requested",
                            r.audio_tracks.unwrap_or(0)
                        ),
                    );
                } else {
                    next(
                        &mut self.review,
                        "open",
                        "BLOCKED: no playable H.264 clip in the first page".into(),
                    );
                    self.review.step = 4;
                }
            }
            2 => {
                if info.open && !info.tracks.is_empty() && self.preview.is_some() {
                    self.video.send(VCmd::Play);
                    next(
                        &mut self.review,
                        "play",
                        format!(
                            "{} tracks, source {}x{}",
                            info.tracks.len(),
                            info.src_size.0,
                            info.src_size.1
                        ),
                    );
                } else if waited > 15.0 {
                    next(
                        &mut self.review,
                        "play",
                        format!("TIMEOUT: open={} error={:?}", info.open, info.error),
                    );
                    self.review.step = 4;
                }
            }
            3 => {
                if waited > 2.0 {
                    let msg = format!(
                        "position {:.1} s, playing {}, presented {}, output '{}', skew p95 {:.1} ms",
                        info.pos_s,
                        info.playing,
                        info.presented,
                        info.audio_output,
                        info.av_skew_p95_ms
                    );
                    self.request_shot(ctx, &dir, "02-player-playing");
                    next(&mut self.review, "02-player-playing", msg);
                }
            }
            4 => {
                if info.tracks.len() >= 2 {
                    if let Some(e) = self.ui_tracks.get_mut(1) {
                        *e = (0.5, true);
                    }
                    self.video.send(VCmd::SetTrack {
                        index: 1,
                        gain: 0.5,
                        muted: true,
                    });
                }
                if info.open && info.duration_s > 0.0 {
                    self.seek_tag += 1;
                    self.video.send(VCmd::Seek {
                        t: (info.duration_s * 0.5 * 1e7) as i64,
                        tag: self.seek_tag,
                    });
                }
                next(
                    &mut self.review,
                    "mute+seek",
                    "track 2 muted at 50 %, seek to the middle".into(),
                );
            }
            5 => {
                if waited > 1.5 {
                    self.video.send(VCmd::Pause);
                    let msg = format!(
                        "position {:.1} s of {:.1} s, track states {:?}",
                        info.pos_s,
                        info.duration_s,
                        info.tracks
                            .iter()
                            .map(|t| (t.muted, (t.gain * 100.0) as u32))
                            .collect::<Vec<_>>()
                    );
                    self.request_shot(ctx, &dir, "03-track-muted-seek");
                    next(&mut self.review, "03-track-muted-seek", msg);
                }
            }
            6 => {
                let other: Vec<ClipRow> = (0..self.total.min(PAGE))
                    .filter_map(|i| self.row(i).cloned())
                    .filter(|r| {
                        r.state == ClipState::Available && r.video_codec.as_deref() != Some("h264")
                    })
                    .collect();
                if let Some(r) = other.first() {
                    self.select(r);
                    self.open_selected();
                    next(
                        &mut self.review,
                        "unsupported",
                        format!("clip with codec {:?} selected", r.video_codec),
                    );
                } else {
                    next(
                        &mut self.review,
                        "unsupported",
                        "N/A: no non-H.264 clip in the synthetic library".into(),
                    );
                    self.review.step = 8;
                }
            }
            7 => {
                if waited > 0.6 {
                    let msg = format!("notice shown: {}", self.notice.is_some());
                    self.request_shot(ctx, &dir, "04-unsupported-clip");
                    next(&mut self.review, "04-unsupported-clip", msg);
                }
            }
            8 => {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(800.0, 460.0)));
                next(
                    &mut self.review,
                    "resize",
                    "window resized to 800x460 logical points".into(),
                );
            }
            9 => {
                if waited > 3.0 {
                    let msg = format!(
                        "pixels per point {:.2}, window {:.0} pt wide, preview panel x {:.0} w {:.0}, grid x {:.0} w {:.0}, panels {:?}, root {:?}",
                        ctx.pixels_per_point(),
                        ctx.content_rect().width(),
                        self.review.preview_rect.0,
                        self.review.preview_rect.1,
                        self.review.grid_rect.0,
                        self.review.grid_rect.1,
                        self.review.panels,
                        self.review.root
                    );
                    self.request_shot(ctx, &dir, "05-small-window");
                    next(&mut self.review, "05-small-window", msg);
                }
            }
            10 => {
                // Task 020: the advanced filters expanded
                self.filters_open = true;
                self.min_mib = 1;
                self.apply_inputs();
                next(
                    &mut self.review,
                    "filters",
                    "filters row expanded, minimum size 1 MiB".into(),
                );
            }
            11 => {
                if waited > 1.5 {
                    let msg = format!(
                        "active filters {}, clips in view {}",
                        self.filters_active(),
                        self.total
                    );
                    self.request_shot(ctx, &dir, "06-filters-open");
                    next(&mut self.review, "06-filters-open", msg);
                }
            }
            12 => {
                self.search = "zzqqxx-no-such-clip".into();
                self.apply_inputs();
                next(
                    &mut self.review,
                    "search",
                    "a text that matches nothing".into(),
                );
            }
            13 => {
                if waited > 1.5 {
                    let msg = format!("clips in view {} (empty-result state expected)", self.total);
                    self.request_shot(ctx, &dir, "07-no-results");
                    next(&mut self.review, "07-no-results", msg);
                }
            }
            14 => {
                self.search.clear();
                self.clear_filters();
                self.filters_open = false;
                self.apply_inputs();
                self.about.toggle();
                next(&mut self.review, "about", "About window opened".into());
            }
            15 => {
                if waited > 1.0 {
                    let msg = format!("build id '{}'", crate::about::BUILD_ID);
                    self.request_shot(ctx, &dir, "08-about");
                    next(&mut self.review, "08-about", msg);
                }
            }
            16 => {
                self.about.toggle();
                next(
                    &mut self.review,
                    "about-close",
                    "About window closed".into(),
                );
            }
            17 if waited > 1.0 => {
                let log = self.review.log.join("\n");
                let _ = std::fs::write(dir.join("ui-review-log.txt"), log);
                self.video.send(VCmd::Close);
                self.review.step = 99;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {}
        }
    }

    fn finish_bench(&mut self, ctx: &egui::Context) {
        self.write_results(false);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn bench_active(&self) -> bool {
        self.args.bench.is_some() && !self.bench.done
    }

    fn apply_op(&mut self, op: &Op) {
        match op {
            Op::Sort(k, d) => {
                self.sort = *k;
                self.desc = *d;
            }
            Op::Game(g) => self.game_sel = g.clone(),
            Op::Search(s) => self.search = (*s).to_string(),
            Op::MinMib(m) => self.min_mib = *m,
            Op::Folder => {
                self.views.all = false;
                self.views.checked = self.folders.first().map(|f| f.id).into_iter().collect();
                self.views.dir = None;
            }
            Op::Reset => {
                self.sort = SortKey::Date;
                self.desc = true;
                self.game_sel = GameFilter::Any;
                self.search.clear();
                self.min_mib = 0;
                self.views.all = true;
                self.views.checked.clear();
                self.views.dir = None;
                self.views.fav_only = false;
            }
        }
    }

    fn bench_tick(&mut self, ctx: &egui::Context, cost_ms: f64) {
        if !self.bench_active() {
            return;
        }
        if self.started.elapsed() > Duration::from_secs(1200) {
            self.bench.results.push(Json::obj([
                ("step", Json::str("watchdog")),
                ("note", Json::str("benchmark aborted after 1200 s")),
            ]));
            self.bench.done = true;
            self.finish_bench(ctx);
            return;
        }
        if self.bench.cur.is_none() {
            match self.bench.steps.pop_front() {
                Some(s) => {
                    self.bench.cur = Some(s);
                    self.bench.begun = None;
                    self.bench.k = 0;
                    self.bench.aux.clear();
                }
                None => {
                    self.bench.done = true;
                    self.finish_bench(ctx);
                    return;
                }
            }
        }
        let Some(step) = self.bench.cur.clone() else {
            return;
        };
        let now = Instant::now();
        let first = self.bench.begun.is_none();
        if first {
            self.bench.begun = Some(now);
            eprintln!(
                "[bench {:.1}s] start {step:?}",
                self.started.elapsed().as_secs_f64()
            );
        }
        let begun = self.bench.begun.unwrap_or(now);
        let elapsed = now.duration_since(begun).as_secs_f32();
        let mut finished: Option<Json> = None;
        match step {
            Step::WaitFirstPage => {
                ctx.request_repaint_after(Duration::from_millis(20));
                if let Some(t) = self.first_page_ms {
                    finished = Some(Json::obj([
                        ("step", Json::str("first_page")),
                        (
                            "time_from_process_start_to_first_rows_drawn_ms",
                            Json::Num(t),
                        ),
                        ("db_open_ms", Json::Num(self.db_open_ms)),
                        ("db_ms_of_first_query", Json::Num(self.last_db_ms)),
                        ("rows_in_view", Json::UInt(self.total.max(0) as u64)),
                        (
                            "note",
                            Json::str(
                                "window and renderer start-up is included; the library thread opens the database before the window exists",
                            ),
                        ),
                    ]));
                } else if elapsed > 30.0 {
                    finished = Some(Json::obj([
                        ("step", Json::str("first_page")),
                        ("status", Json::str("TIMEOUT: no rows drawn within 30 s")),
                    ]));
                }
            }
            Step::WaitThumbsSettled => {
                ctx.request_repaint_after(Duration::from_millis(30));
                if first {
                    self.bench.snap = self.thumb_snapshot();
                }
                let load = self.thumbs.load();
                // settled = rows are on screen, every visible card has a thumbnail or an explicit placeholder, and the service is idle
                let idle = load == (0, 0, 0)
                    && self.visible_with_data > 0
                    && self.visible_decodable > 0
                    && self.visible_wanting == 0;
                // settled = nothing queued, nothing in flight, nothing waiting for the UI, for 3 consecutive checks
                self.bench.k = if idle { self.bench.k + 1 } else { 0 };
                if self.bench.k >= 3 || elapsed > 60.0 {
                    finished = Some(Json::obj([
                        ("step", Json::str("visible_thumbnails")),
                        ("time_to_settle_s", Json::Num(f64::from(elapsed))),
                        ("timed_out", Json::Bool(self.bench.k < 3)),
                        ("thumbnail_work", self.thumb_delta(self.bench.snap)),
                        ("cards_on_screen", Json::UInt(self.cards_drawn as u64)),
                        (
                            "visible_decodable_cards",
                            Json::UInt(self.visible_decodable as u64),
                        ),
                    ]));
                }
            }
            Step::SeekDecodable => {
                ctx.request_repaint();
                let rows = self.bench_rows();
                finished = Some(
                    match rows.iter().position(|r| placeholder_reason(r).is_none()) {
                        Some(i) => {
                            let y = (i / self.grid_cols.max(1)) as f32 * self.grid_item_h;
                            self.scroll_set = Some(y);
                            Json::obj([
                                ("step", Json::str("seek_first_decodable")),
                                ("row_index", Json::UInt(i as u64)),
                                ("scroll_px", Json::Num(f64::from(y))),
                            ])
                        }
                        None => Json::obj([
                            ("step", Json::str("seek_first_decodable")),
                            (
                                "status",
                                Json::str(
                                    "N/A: no clip that can have a thumbnail among the first 1000 rows",
                                ),
                            ),
                        ]),
                    },
                );
            }
            Step::Mem(label) => {
                let j = self.mem_json(label);
                self.bench.mem.push(j);
                finished = Some(Json::obj([("step", Json::str(format!("mem:{label}")))]));
            }
            Step::Scroll(label) => {
                ctx.request_repaint();
                let secs = self.args.scroll_secs.max(1.0);
                let max_y = (self.content_h - self.viewport_h).max(0.0);
                if first {
                    self.list_mode = false;
                    self.bench.snap = self.thumb_snapshot();
                    self.scroll_set = Some(0.0);
                    self.rec_begin();
                    self.bench.flag = max_y <= 0.0;
                }
                if self.bench.flag {
                    self.rec.on = false;
                    finished = Some(Json::obj([
                        ("step", Json::str(format!("scroll:{label}"))),
                        (
                            "status",
                            Json::str("N/A: content shorter than the viewport"),
                        ),
                    ]));
                } else {
                    // down in `secs`, then up in `secs`, at constant speed
                    let t = elapsed / secs;
                    let y = if t < 1.0 {
                        t * max_y
                    } else {
                        (2.0 - t).max(0.0) * max_y
                    };
                    self.scroll_set = Some(y);
                    if t >= 2.0 {
                        let rec = self.rec_end();
                        finished = Some(Json::obj([
                            ("step", Json::str(format!("scroll:{label}"))),
                            ("scroll_px", Json::Num(f64::from(max_y))),
                            ("secs_per_direction", Json::Num(f64::from(secs))),
                            ("speed_px_per_s", Json::Num(f64::from(max_y / secs))),
                            ("frames", rec),
                            ("thumbnail_work", self.thumb_delta(self.bench.snap)),
                            (
                                "texture_mib_end",
                                Json::Num(self.tex_bytes as f64 / 1_048_576.0),
                            ),
                            ("pages_cached_end", Json::UInt(self.pages.len() as u64)),
                        ]));
                    }
                }
            }
            Step::Fling => {
                ctx.request_repaint();
                let secs = self.args.scroll_secs.max(2.0) * 0.75;
                let max_y = (self.content_h - self.viewport_h).max(0.0);
                if first {
                    self.bench.snap = self.thumb_snapshot();
                    self.bench.aux = vec![0.0];
                    self.rec_begin();
                }
                if elapsed >= self.bench.aux[0] as f32 * 0.25 && max_y > 0.0 {
                    let r = &mut self.bench.rng;
                    *r ^= *r << 13;
                    *r ^= *r >> 7;
                    *r ^= *r << 17;
                    self.scroll_set = Some((*r % 10_000) as f32 / 10_000.0 * max_y);
                    self.bench.aux[0] += 1.0;
                }
                if elapsed >= secs {
                    let rec = self.rec_end();
                    finished = Some(Json::obj([
                        ("step", Json::str("fling_random_jumps_every_250ms")),
                        ("jumps", Json::UInt(self.bench.aux[0] as u64)),
                        ("frames", rec),
                        ("thumbnail_work", self.thumb_delta(self.bench.snap)),
                        ("pending_pages_end", Json::UInt(self.pending.len() as u64)),
                    ]));
                }
            }
            Step::Ops => finished = self.bench_ops(ctx, first, cost_ms),
            Step::RestoreView => {
                // the burst of the previous step leaves a narrow filter on screen; the playback steps need the whole library back
                ctx.request_repaint();
                if first {
                    self.apply_op(&Op::Reset);
                    self.apply_inputs();
                    self.bench.k = self.gen_no as usize;
                } else if self.shown_gen == self.gen_no
                    && self.gen_no as usize == self.bench.k
                    && self.visible_with_data > 0
                {
                    finished = Some(Json::obj([
                        ("step", Json::str("restore_view")),
                        ("rows_matched", Json::UInt(self.total.max(0) as u64)),
                    ]));
                } else if elapsed > 20.0 {
                    finished = Some(Json::obj([
                        ("step", Json::str("restore_view")),
                        (
                            "status",
                            Json::str("TIMEOUT: library view not restored within 20 s"),
                        ),
                    ]));
                }
            }
            Step::Unsupported => {
                let mut out = Vec::new();
                let rows = self.bench_rows();
                for (what, pick) in [("hevc", 0usize), ("damaged", 1)] {
                    let cand = rows
                        .iter()
                        .find(|r| match pick {
                            0 => {
                                r.video_codec.as_deref() == Some("hevc")
                                    && r.state == ClipState::Available
                            }
                            _ => r.meta_state == MetaState::Damaged,
                        })
                        .cloned();
                    match cand {
                        Some(row) => {
                            self.select(&row);
                            self.open_selected();
                            out.push(Json::obj([
                                ("case", Json::str(what)),
                                ("clip", Json::str(row.file_name.clone())),
                                (
                                    "message_shown",
                                    Json::str(self.notice.clone().unwrap_or_default()),
                                ),
                                ("player_thread_started", Json::Bool(self.video.started())),
                            ]));
                        }
                        None => out.push(Json::obj([
                            ("case", Json::str(what)),
                            ("status", Json::str("N/A: no such clip in the loaded pages")),
                        ])),
                    }
                }
                finished = Some(Json::obj([
                    ("step", Json::str("unsupported_and_damaged_clips")),
                    ("cases", Json::Arr(out)),
                ]));
            }
            Step::Play => finished = self.bench_play(ctx, first, elapsed),
            Step::SeekSeries => finished = self.bench_seek_series(ctx, first, elapsed),
            Step::OpenLoop(n) => finished = self.bench_open_loop(ctx, first, n),
            Step::ShutdownVideo => {
                self.video.shutdown();
                self.preview = None;
                finished = Some(Json::obj([("step", Json::str("player_thread_shutdown"))]));
            }
            Step::Idle(secs) => {
                if first {
                    self.bench.aux = vec![self.frames_total as f64];
                    self.rec_begin(); // per-frame UI CPU time during idle (supplements the process CPU time sampled by the runner)
                    // no repaint is requested: the window must sleep
                }
                ctx.request_repaint_after(Duration::from_millis(500));
                if elapsed >= secs {
                    let frames = self.frames_total as f64 - self.bench.aux[0];
                    finished = Some(Json::obj([
                        ("step", Json::str("idle")),
                        ("seconds", Json::Num(f64::from(secs))),
                        ("frames_drawn", Json::Num(frames)),
                        ("frames_per_second", Json::Num(frames / f64::from(secs))),
                        ("frames", self.rec_end()),
                        (
                            "note",
                            Json::str(
                                "a repaint was requested every 500 ms by the script itself; frames above that rate would be the application's own",
                            ),
                        ),
                    ]));
                }
            }
        }
        if let Some(j) = finished {
            eprintln!(
                "[bench {:.1}s] done  {step:?}",
                self.started.elapsed().as_secs_f64()
            );
            self.bench.results.push(j);
            self.bench.cur = None;
            self.write_results(true);
            ctx.request_repaint(); // the next step (or the end of the script) runs in the next frame
        }
    }

    fn bench_ops(&mut self, ctx: &egui::Context, first: bool, cost_ms: f64) -> Option<Json> {
        ctx.request_repaint();
        if first {
            let games: Vec<String> = self.games.iter().filter_map(|g| g.0.clone()).collect();
            let g0 = games.first().cloned().unwrap_or_default();
            let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
            let mut ops: Vec<(String, Op)> = vec![
                ("sort name asc".into(), Op::Sort(SortKey::Name, false)),
                ("sort size desc".into(), Op::Sort(SortKey::Size, true)),
                ("sort length desc".into(), Op::Sort(SortKey::Duration, true)),
                ("sort date desc".into(), Op::Sort(SortKey::Date, true)),
            ];
            if !g0.is_empty() {
                ops.push((format!("game = {g0}"), Op::Game(GameFilter::Named(g0))));
            }
            ops.extend([
                ("game = (no game)".into(), Op::Game(GameFilter::NoGame)),
                ("game = any".into(), Op::Game(GameFilter::Any)),
                ("search \"mkv\"".into(), Op::Search("mkv")),
                ("search \"\"".into(), Op::Search("")),
                ("min size 5 MiB".into(), Op::MinMib(5)),
                ("min size 0".into(), Op::MinMib(0)),
                ("folder = first".into(), Op::Folder),
                ("reset".into(), Op::Reset),
            ]);
            let _ = leak;
            self.bench.ops = ops;
            self.bench.k = 0;
            self.bench.aux.clear();
            self.bench.marks.clear();
            self.bench.cpu_max_since = 0.0;
            self.bench.snap = self.thumb_snapshot();
            self.bench.flag = false;
        }
        self.bench.cpu_max_since = self.bench.cpu_max_since.max(cost_ms);
        // a pending operation completes when the answer to ITS question is on screen and a frame with it has been drawn
        if let Some((t0, gen_no, label)) = self.bench.op_pending.clone() {
            if self.shown_gen == gen_no && self.gen_no == gen_no {
                let latency = ms_since(t0);
                self.bench.marks.push((label.clone(), latency));
                self.bench.aux.push(latency);
                self.bench.results.push(Json::obj([
                    ("step", Json::str(format!("op:{label}"))),
                    (
                        "ui_latency_ms_input_to_frame_with_new_rows",
                        Json::Num(latency),
                    ),
                    ("db_ms", Json::Num(self.last_db_ms)),
                    ("rows_matched", Json::UInt(self.total.max(0) as u64)),
                    (
                        "max_ui_frame_cost_ms_since_input",
                        Json::Num(self.bench.cpu_max_since),
                    ),
                ]));
                self.bench.op_pending = None;
                self.bench.cpu_max_since = 0.0;
            } else if t0.elapsed() > Duration::from_secs(20) {
                self.bench.results.push(Json::obj([
                    ("step", Json::str(format!("op:{label}"))),
                    ("status", Json::str("TIMEOUT: no answer within 20 s")),
                ]));
                self.bench.op_pending = None;
            } else {
                return None;
            }
        }
        if self.bench.k < self.bench.ops.len() {
            let (label, op) = self.bench.ops[self.bench.k].clone();
            self.bench.k += 1;
            self.apply_op(&op);
            self.apply_inputs();
            self.bench.op_pending = Some((Instant::now(), self.gen_no, label));
            return None;
        }
        // burst: six different inputs within one frame; only the last may end up on screen
        if !self.bench.flag {
            self.bench.flag = true;
            let before = self.stale_responses;
            let t0 = Instant::now();
            for op in [
                Op::Sort(SortKey::Size, false),
                Op::Search("clip"),
                Op::Sort(SortKey::Name, true),
                Op::MinMib(2),
                Op::Search("mp4"),
                Op::Sort(SortKey::Duration, false),
            ] {
                self.apply_op(&op);
                self.apply_inputs();
            }
            let final_query = self.query.clone();
            self.bench.aux.push(before as f64);
            self.bench.marks.push(("burst".into(), 0.0));
            self.bench.op_pending =
                Some((t0, self.gen_no, "burst of 6 inputs in one frame".into()));
            self.bench.snap[0] = self.gen_no;
            let _ = final_query;
            return None;
        }
        let before = self.bench.aux.last().copied().unwrap_or(0.0) as u64;
        let consistent = self.shown_query == self.query && self.shown_gen == self.gen_no;
        let mut lat: Vec<f64> = self
            .bench
            .marks
            .iter()
            .filter(|(l, _)| l != "burst")
            .map(|(_, v)| *v)
            .collect();
        lat.sort_by(f64::total_cmp);
        let out = Json::obj([
            ("step", Json::str("sort_filter_summary")),
            ("operations", Json::UInt(lat.len() as u64)),
            ("ui_latency_ms", stats(&lat)),
            ("burst_final_state_consistent", Json::Bool(consistent)),
            (
                "stale_responses_discarded_in_burst",
                Json::UInt(self.stale_responses.saturating_sub(before)),
            ),
            (
                "definition",
                Json::str(
                    "latency = from applying the input (inside the UI frame, like a click handler) to the end of the first frame that draws the rows of the new query; excludes the display's own present latency (about one refresh interval)",
                ),
            ),
        ]);
        self.apply_op(&Op::Reset);
        self.apply_inputs();
        Some(out)
    }

    /// Opens and closes the selected clip `n` times on the same player thread; records memory and handles after every cycle (leak slope).
    fn bench_open_loop(&mut self, ctx: &egui::Context, first: bool, n: usize) -> Option<Json> {
        ctx.request_repaint_after(Duration::from_millis(10));
        let info = self.video.info();
        // bench.k: 2*cycle = request the open, 2*cycle+1 = wait for the first frame, then close
        if first {
            self.bench.marks.clear();
            self.bench.aux.clear();
            if self.selected.is_none() {
                return Some(Json::obj([
                    ("step", Json::str("open_close_loop")),
                    ("status", Json::str("BLOCKED: no selected clip")),
                ]));
            }
            self.open_lat.clear();
        }
        let cycle = self.bench.k / 2;
        if cycle >= n {
            let rows: Vec<Json> = self
                .bench
                .aux
                .chunks(4)
                .map(|c| {
                    Json::obj([
                        ("cycle", Json::UInt(c[0] as u64)),
                        ("open_to_first_frame_ms", Json::Num(c[1])),
                        ("private_mib", Json::Num(c[2])),
                        ("handles", Json::UInt(c[3] as u64)),
                    ])
                })
                .collect();
            return Some(Json::obj([
                ("step", Json::str("open_close_loop")),
                ("cycles", Json::Arr(rows)),
            ]));
        }
        if self.bench.k.is_multiple_of(2) {
            if info.open {
                return None; // the previous close has not been processed yet
            }
            self.open_selected();
            self.bench.k += 1;
            self.bench.begun_cycle = Some(Instant::now());
        } else if let Some(e) = &info.error {
            return Some(Json::obj([
                ("step", Json::str("open_close_loop")),
                ("status", Json::str(format!("FAIL: {e}"))),
            ]));
        } else if info.open && self.open_t.is_none() {
            let m = MemPoint::capture("loop");
            let lat = self.open_lat.last().copied().unwrap_or(f64::NAN);
            self.bench
                .aux
                .extend([cycle as f64, lat, m.private_mib, m.handles as f64]);
            self.video.send(VCmd::Close);
            self.bench.k += 1;
        } else if self
            .bench
            .begun_cycle
            .is_some_and(|t| t.elapsed() > Duration::from_secs(20))
        {
            return Some(Json::obj([
                ("step", Json::str("open_close_loop")),
                ("status", Json::str("FAIL: no first frame within 20 s")),
            ]));
        }
        None
    }

    /// Bench only: the first 1000 rows of the whole library (own read connection), so that the choice of the clip to open does not depend
    /// on which pages happen to be cached at the current scroll position.
    fn bench_rows(&self) -> Vec<ClipRow> {
        let path = self.args.dirs.db_path();
        library::query::Reader::open(&path)
            .and_then(|r| r.page(&ClipQuery::default(), 0, 1000))
            .unwrap_or_default()
    }

    /// SEEK-R02 (Task 020): `--seek-targets t1,t2,...` (seconds) x `--seek-reps` on the first playable H.264 clip, in the real window. One seek at a time;
    /// each waits for the frame of its tag to be uploaded by the UI (the latency recorded is request -> upload, NOT physical presentation). `--seek-kind`:
    /// `exact` (the product's exact seek), `preview` (the fast drag preview), `burst` (12 preview seeks back to back, then one exact seek: the measured
    /// latency is that of the final exact seek, and the frame must be the exact one - stale frames of the burst must never win).
    fn bench_seek_series(
        &mut self,
        ctx: &egui::Context,
        first: bool,
        elapsed: f32,
    ) -> Option<Json> {
        ctx.request_repaint_after(Duration::from_millis(8));
        if first {
            let rows = self.bench_rows();
            let cand = rows
                .iter()
                .find(|r| {
                    r.state == ClipState::Available
                        && r.video_codec.as_deref() == Some("h264")
                        && r.meta_state == MetaState::Complete
                        && std::path::Path::new(&r.path).is_file()
                })
                .cloned();
            let Some(row) = cand else {
                return Some(Json::obj([
                    ("step", Json::str("seek_series")),
                    ("status", Json::str("N/A: no playable H.264 clip")),
                ]));
            };
            let targets: Vec<f64> = self
                .args
                .seek_targets
                .clone()
                .unwrap_or_default()
                .split(',')
                .filter_map(|v| v.trim().parse().ok())
                .collect();
            if targets.is_empty() {
                return Some(Json::obj([
                    ("step", Json::str("seek_series")),
                    ("status", Json::str("FAIL: --seek-targets is empty")),
                ]));
            }
            self.seek_series = SeekSeries::default();
            for _ in 0..self.args.seek_reps.max(1) {
                self.seek_series.plan.extend(targets.iter().copied());
            }
            self.select(&row);
            self.open_selected();
            self.bench.marks = vec![(row.file_name, 0.0)];
            self.seek_lat.clear();
        }
        let info = self.video.info();
        if let Some(e) = &info.error {
            return Some(Json::obj([
                ("step", Json::str("seek_series")),
                ("status", Json::str(format!("FAIL: player error: {e}"))),
            ]));
        }
        let kind = self.args.seek_kind.clone();
        let ss = &mut self.seek_series;
        if ss.phase == 0 {
            // wait for the open + first frame, then settle for a moment
            if info.open && self.open_t.is_none() && info.duration_s > 0.0 {
                ss.phase = 1;
                ss.settle_at = elapsed + 1.0;
            } else if elapsed > 30.0 {
                return Some(Json::obj([
                    ("step", Json::str("seek_series")),
                    (
                        "status",
                        Json::str("FAIL: the clip did not open within 30 s"),
                    ),
                ]));
            }
            return None;
        }
        if ss.phase == 1 {
            if elapsed >= ss.settle_at {
                ss.phase = 2;
                self.video.send(VCmd::Pause);
                self.rec_begin();
            }
            return None;
        }
        // phase 2: one seek at a time
        let ss = &mut self.seek_series;
        if let Some((tag, at)) = ss.waiting {
            if self.seek_t.is_some_and(|(t, _)| t == tag) {
                if at.elapsed() > Duration::from_secs(15) {
                    ss.timeouts += 1;
                    ss.waiting = None;
                    self.seek_t = None;
                }
                return None;
            }
            // the frame of this tag was uploaded: record it (the latency is the one `seek_lat` took at the upload)
            let lat = self.seek_lat.last().copied().unwrap_or(f64::NAN);
            let target = ss.plan.get(ss.next).copied().unwrap_or(0.0);
            let (pts, dev, dec, skipped) = match &info.last_seek {
                Some(l) if (l.target_s - target).abs() < 0.2 => (
                    l.pts_s,
                    l.pts_s.map(|p| (p - target) * 1e3),
                    l.decode_ms,
                    l.skipped,
                ),
                _ => (None, None, f64::NAN, 0),
            };
            ss.rows.push(Json::obj([
                ("target_s", Json::Num(target)),
                ("kind", Json::str(kind.clone())),
                ("ui_latency_ms", Json::Num(lat)),
                ("decode_ms", Json::Num(dec)),
                ("frames_skipped", Json::UInt(u64::from(skipped))),
                ("delivered_pts_s", pts.map_or(Json::Null, Json::Num)),
                ("deviation_ms", dev.map_or(Json::Null, Json::Num)),
            ]));
            ss.lat.push(lat);
            ss.dec.push(dec);
            if let Some(d) = dev {
                ss.dev.push(d);
            }
            ss.waiting = None;
            ss.next += 1;
            ss.gap_until = elapsed + 0.15;
            return None;
        }
        if elapsed < ss.gap_until {
            return None;
        }
        let Some(&target) = ss.plan.get(ss.next) else {
            // done
            let rec = self.rec_end();
            let ss = &self.seek_series;
            return Some(Json::obj([
                ("step", Json::str("seek_series")),
                ("clip", Json::str(self.bench.marks[0].0.clone())),
                ("kind", Json::str(kind)),
                ("seeks", Json::UInt(ss.rows.len() as u64)),
                ("timeouts", Json::UInt(ss.timeouts)),
                ("ui_latency_ms", stats(&ss.lat)),
                ("decode_ms", stats(&ss.dec)),
                ("deviation_ms", stats(&ss.dev)),
                ("ui_frames_during_series", rec),
                ("rows", Json::Arr(ss.rows.clone())),
                (
                    "note",
                    Json::str(
                        "latency = request to the UI upload of the frame of that request (not physical presentation); decode_ms = decode-thread time from the request to the delivery",
                    ),
                ),
            ]));
        };
        self.seek_tag += 1;
        let tag = self.seek_tag;
        self.seek_t = Some((tag, Instant::now()));
        let t = (target * 1e7) as i64;
        match kind.as_str() {
            "preview" => self.video.send(VCmd::SeekPreview { t, tag }),
            "burst" => {
                for k in 0..12_i32 {
                    let wob = (f64::from(k) - 6.0) * 0.37;
                    self.video.send(VCmd::SeekPreview {
                        t: ((target + wob).max(0.0) * 1e7) as i64,
                        tag: tag.wrapping_add(10_000_000 + u64::try_from(k).unwrap_or(0)), // other tags: only the exact seek answers `tag`
                    });
                }
                self.video.send(VCmd::Seek { t, tag });
            }
            _ => self.video.send(VCmd::Seek { t, tag }),
        }
        let ss = &mut self.seek_series;
        ss.waiting = Some((tag, Instant::now()));
        None
    }

    fn bench_play(&mut self, ctx: &egui::Context, first: bool, elapsed: f32) -> Option<Json> {
        ctx.request_repaint_after(Duration::from_millis(16));
        // phases (bench.k): 0 open, 1 playing, 2 seeking, 3 close
        if first {
            let rows = self.bench_rows();
            let cand = rows
                .iter()
                .find(|r| {
                    r.state == ClipState::Available
                        && r.video_codec.as_deref() == Some("h264")
                        && r.meta_state == MetaState::Complete
                        && std::path::Path::new(&r.path).is_file()
                })
                .cloned();
            match cand {
                Some(row) => {
                    self.select(&row);
                    self.open_selected();
                    self.bench.aux = vec![f64::from(row.duration_ms.unwrap_or(0) as i32), 0.0, 0.0];
                    self.bench.marks = vec![(row.file_name, 0.0)];
                }
                None => {
                    // e.g. the synthetic 50 000-record library: the rows exist only in the database, there is no file to play
                    self.selected = None;
                    return Some(Json::obj([
                        ("step", Json::str("playback")),
                        (
                            "status",
                            Json::str(
                                "N/A: the library has no readable available H.264 file with complete metadata (synthetic records have no files)",
                            ),
                        ),
                    ]));
                }
            }
            self.bench.played_frames = 0;
        }
        let info = self.video.info();
        match self.bench.k {
            0 => {
                if let Some(e) = &info.error {
                    return Some(Json::obj([
                        ("step", Json::str("playback")),
                        ("status", Json::str(format!("FAIL: open error: {e}"))),
                    ]));
                }
                if self.open_t.is_none() && info.open {
                    let m = self.mem_json("player_open_first_frame");
                    self.bench.mem.push(m);
                    self.video.send(VCmd::Play);
                    self.bench.k = 1;
                    self.bench.aux[1] = f64::from(elapsed);
                    self.bench.played_frames = 0;
                    self.frame_to_ui.clear();
                    self.rec_begin();
                } else if elapsed > 20.0 {
                    return Some(Json::obj([
                        ("step", Json::str("playback")),
                        ("status", Json::str("FAIL: no first frame within 20 s")),
                    ]));
                }
            }
            1 => {
                let secs = (self.args.play_secs)
                    .min((self.bench.aux[0] / 1000.0 - 1.0) as f32)
                    .max(2.0);
                if elapsed - self.bench.aux[1] as f32 >= secs {
                    let rec = self.rec_end();
                    let m = self.mem_json("player_playing_end");
                    self.bench.mem.push(m);
                    self.bench.results.push(Json::obj([
                        ("step", Json::str("playback_window")),
                        ("clip", Json::str(self.bench.marks[0].0.clone())),
                        ("seconds", Json::Num(f64::from(secs))),
                        (
                            "open_to_first_frame_ms",
                            Json::Arr(self.open_lat.iter().map(|v| Json::Num(*v)).collect()),
                        ),
                        ("player_open_ms", Json::Num(info.open_ms)),
                        (
                            "frames_uploaded_by_ui",
                            Json::UInt(self.bench.played_frames),
                        ),
                        ("presented", Json::UInt(info.presented)),
                        ("dropped_late", Json::UInt(info.dropped_late)),
                        ("mailbox_overwritten", Json::UInt(info.mailbox_overwritten)),
                        ("decoder_gpu_frames", Json::UInt(info.gpu_frames)),
                        ("decoder_system_memory_frames", Json::UInt(info.sys_frames)),
                        ("ui_frames", rec),
                        (
                            "decoded_frame_ready_to_uploaded_ms",
                            stats(&self.frame_to_ui),
                        ),
                        ("audio", Json::str("none (no audible output in this phase)")),
                    ]));
                    self.video.send(VCmd::Pause);
                    self.bench.k = 2;
                    self.bench.aux[2] = elapsed.into();
                    self.bench.snap[1] = 0;
                }
            }
            2 => {
                // three seeks inside the verified range, each waits for its frame
                if self.seek_t.is_none() {
                    let n = self.seek_lat.len() as u64;
                    if n >= 3 || elapsed - self.bench.aux[2] as f32 > 20.0 {
                        self.bench.k = 3;
                    } else {
                        let frac = [0.25, 0.5, 0.75][n as usize];
                        let dur = info.duration_s.max(1.0);
                        self.seek_tag += 1;
                        self.seek_t = Some((self.seek_tag, Instant::now()));
                        self.video.send(VCmd::Seek {
                            t: (frac * dur * 1e7) as i64,
                            tag: self.seek_tag,
                        });
                    }
                } else if elapsed - self.bench.aux[2] as f32 > 20.0 {
                    self.bench.k = 3;
                }
            }
            _ => {
                self.video.send(VCmd::Close);
                let m = self.mem_json("player_closed_thread_alive");
                self.bench.mem.push(m);
                return Some(Json::obj([
                    ("step", Json::str("playback_seek_and_close")),
                    (
                        "seek_to_frame_ms",
                        Json::Arr(self.seek_lat.iter().map(|v| Json::Num(*v)).collect()),
                    ),
                    ("seeks_completed", Json::UInt(self.seek_lat.len() as u64)),
                ]));
            }
        }
        None
    }
}

fn group_code(g: GroupBy) -> u8 {
    match g {
        GroupBy::Game => 1,
        GroupBy::Month => 2,
        GroupBy::Folder => 3,
    }
}

fn paint_item(
    painter: &egui::Painter,
    rect: Rect,
    c: &ClipRow,
    tex: Option<&Tex>,
    reason: Option<&str>,
    selected: bool,
    list: bool,
) {
    let bg = if selected {
        crate::theme::ACCENT_BG
    } else {
        crate::theme::BG_CARD
    };
    painter.rect_filled(rect, 4.0, bg);
    let (fg, dim) = (crate::theme::TEXT, GREY);
    let font = FontId::proportional(11.0);
    let trect = if list {
        Rect::from_min_size(
            rect.min + Vec2::new(6.0, 3.0),
            Vec2::new(TILE.0 as f32 * 0.6, TILE.1 as f32 * 0.6),
        )
    } else {
        // 057: the picture fills the card width (16:9)
        let w = rect.width() - 16.0;
        Rect::from_min_size(rect.min + Vec2::new(8.0, 8.0), Vec2::new(w, w * 9.0 / 16.0))
    };
    if let Some(t) = tex {
        painter.image(
            t.handle.id(),
            trect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.rect_filled(trect, 6.0, crate::theme::BG_WIDGET);
        // three states that differ at a glance: loading (dim), no thumbnail for this file (text), a failure (warning colour)
        let (text, col) = match reason {
            None => (t("card.loading"), dim),
            Some("brak podglądu") => (t("card.nothumb"), crate::theme::WARNING),
            Some(r @ ("brak pliku" | "dysk niedostępny" | "uszkodzony" | "nieobsługiwany")) => {
                (card_word(r), crate::theme::WARNING)
            }
            Some(r) => (card_word(r), dim),
        };
        if !list {
            // a drawn film-frame mark (no glyph font dependency)
            let c = trect.center() - Vec2::new(0.0, 12.0);
            let r = (trect.height() * 0.12).clamp(8.0, 20.0);
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::new(r * 2.4, r * 1.8)),
                4.0,
                egui::Stroke::new(1.5, col),
                egui::StrokeKind::Inside,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(-r * 0.4, -r * 0.5),
                    c + Vec2::new(-r * 0.4, r * 0.5),
                    c + Vec2::new(r * 0.55, 0.0),
                ],
                col,
                egui::Stroke::NONE,
            ));
        }
        // the state text wraps inside the picture (a narrow card must not overflow it)
        let galley = painter.layout(
            text,
            FontId::proportional(if list {
                10.5
            } else if trect.width() < 260.0 {
                11.5
            } else {
                13.0
            }),
            col,
            (trect.width() - 16.0).max(40.0),
        );
        let at = if list {
            trect.center()
        } else {
            trect.center() + Vec2::new(0.0, trect.height() * 0.12)
        };
        painter.galley(at - galley.size() / 2.0, galley, col);
    }
    let date = date_text(c.sort_date_ms);
    let game = c.game.clone().unwrap_or_else(|| "—".into());
    if list {
        let x0 = trect.right() + 10.0;
        painter.text(
            Pos2::new(x0, rect.min.y + 8.0),
            Align2::LEFT_TOP,
            clip_chars(&c.file_name, 60),
            FontId::proportional(13.0),
            fg,
        );
        painter.text(
            Pos2::new(x0, rect.min.y + 28.0),
            Align2::LEFT_TOP,
            format!(
                "{}   ·   {}   ·   {}   ·   {}",
                dur_text(c.duration_ms),
                size_text(c.size_bytes),
                date,
                clip_chars(&game, 24)
            ),
            font.clone(),
            dim,
        );
        if let Some(b) = status_badge(c).map(card_word) {
            painter.text(
                Pos2::new(x0, rect.min.y + 44.0),
                Align2::LEFT_TOP,
                b,
                font,
                crate::theme::WARNING,
            );
        }
    } else {
        // duration in the corner of the picture, the favourite mark in the opposite corner
        let dur = dur_text(c.duration_ms);
        let badge_font = FontId::proportional(12.0);
        let galley = painter.layout_no_wrap(dur, badge_font, crate::theme::TEXT);
        let b = Rect::from_min_size(
            Pos2::new(
                trect.right() - galley.size().x - 18.0,
                trect.bottom() - 28.0,
            ),
            galley.size() + Vec2::new(12.0, 8.0),
        );
        painter.rect_filled(b, 6.0, Color32::from_black_alpha(215));
        painter.galley(b.min + Vec2::new(6.0, 4.0), galley, crate::theme::TEXT);
        if c.favorite {
            // drawn, not typed: the system UI font has no star glyph
            painter.circle_filled(
                trect.right_top() + Vec2::new(-20.0, 20.0),
                14.0,
                Color32::from_black_alpha(190),
            );
            paint_star(
                painter,
                trect.right_top() + Vec2::new(-20.0, 20.0),
                8.0,
                crate::theme::ACCENT,
            );
        }
        let x = rect.min.x + 8.0;
        let y = trect.bottom() + 10.0;
        painter.text(
            Pos2::new(x, y),
            Align2::LEFT_TOP,
            clip_chars(&c.file_name, ((rect.width() - 16.0) / 7.5) as usize),
            FontId::proportional(14.5),
            fg,
        );
        let meta = if game == "—" {
            format!("{date} · {}", size_text(c.size_bytes))
        } else {
            format!(
                "{date} · {} · {}",
                clip_chars(&game, 18),
                size_text(c.size_bytes)
            )
        };
        painter.text(
            Pos2::new(x, y + 20.0),
            Align2::LEFT_TOP,
            meta,
            FontId::proportional(12.5),
            dim,
        );
        let tech = match (c.width, c.height, c.fps_milli) {
            (Some(w), Some(h), Some(f)) if w > 0 && h > 0 => {
                format!("{h}p · {} FPS", (f as f64 / 1000.0).round())
            }
            _ => String::new(),
        };
        if let Some(bdg) = status_badge(c).map(card_word) {
            painter.text(
                Pos2::new(x, y + 38.0),
                Align2::LEFT_TOP,
                bdg,
                font,
                crate::theme::WARNING,
            );
        } else if !tech.is_empty() {
            painter.text(Pos2::new(x, y + 38.0), Align2::LEFT_TOP, tech, font, dim);
        }
    }
}

/// A filled five-point star made of convex triangles (the favourite mark of a card).
fn paint_star(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let pt = |k: usize, rad: f32| {
        let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
        center + Vec2::new(a.cos(), a.sin()) * rad
    };
    for k in 0..10 {
        let (p, q) = (
            pt(k, if k % 2 == 0 { r } else { r * 0.45 }),
            pt(k + 1, if (k + 1) % 2 == 0 { r } else { r * 0.45 }),
        );
        painter.add(egui::Shape::convex_polygon(
            vec![center, p, q],
            color,
            egui::Stroke::NONE,
        ));
    }
}

/// Generation number of the aux question for the latest clips of the Start screen (never equal to a list generation).
const RECENT_GEN: u64 = u64::MAX - 7;
/// The Start screen shows at most this many clips.
const RECENT_N: i64 = 3;
/// The fade and slide when the screen changes.
const SCREEN_FADE: Duration = Duration::from_millis(150);

impl App {
    /// Changes the screen. Nothing is started or stopped by it (the history of Instant Replay and a running recording go on); the picker of the
    /// Recording screen is opened and closed with it, the thumbnail wishes of the screen that is left are dropped.
    fn set_screen(&mut self, s: crate::start_ui::Screen) {
        use crate::start_ui::Screen;
        if s == self.screen {
            return;
        }
        self.recorder.set_open(s == Screen::Recording);
        // Task 056: the player lives on the Library; a clip that plays is paused when the Library is left (its position and the open clip stay), so that
        // no sound is left behind a screen that has no control for it
        if self.screen == Screen::Library && self.video.info().playing {
            self.video.send(VCmd::Pause);
        }
        self.screen = s;
        self.screen_since = if self.ctx.global_style().animation_time > 0.0 {
            Some(Instant::now())
        } else {
            None
        };
        self.last_wants.clear();
        if s == Screen::Start {
            self.recent_stale = true;
        }
        self.ctx.request_repaint();
    }

    /// The latest clips for the Start screen: one small aux question, asked when the list is stale (the screen was entered or the library changed).
    fn request_recent(&mut self) {
        self.recent_stale = false;
        self.q.submit(QueryRequest {
            aux: true,
            generation: RECENT_GEN,
            query: Arc::new(ClipQuery {
                sort: SortKey::Date,
                descending: true,
                scope: FolderScope::All,
                ..ClipQuery::default()
            }),
            pages: vec![(0, RECENT_N)],
            want_count: true,
            ..QueryRequest::default()
        });
    }

    /// The screens other than the Library: drawn in the central area with a short fade (none when animations are off).
    fn other_screen(&mut self, ui: &mut egui::Ui) {
        use crate::start_ui::{Screen, transition};
        let ctx = ui.ctx().clone();
        let (alpha, dy) = match self.screen_since {
            Some(t0) => {
                let (a, dy) = transition(t0.elapsed(), SCREEN_FADE);
                if a >= 1.0 {
                    self.screen_since = None;
                } else {
                    ctx.request_repaint();
                }
                (a, dy)
            }
            None => (1.0, 0.0),
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(crate::theme::BG_APP))
            .show(ui, |ui| {
                let rect = ui.max_rect().translate(Vec2::new(0.0, dy));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                child.set_opacity(alpha);
                match self.screen {
                    Screen::Start => self.start_content(&mut child),
                    Screen::Recording => {
                        let m = crate::start_ui::page_margin(child.max_rect().width());
                        let w = (child.max_rect().width() - 2.0 * m).max(280.0);
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(&mut child, |ui| {
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.add_space(m);
                                    ui.vertical(|ui| {
                                        ui.set_max_width(w);
                                        self.recorder.show_inline(ui);
                                    });
                                });
                            });
                    }
                    Screen::Library => {}
                }
            });
    }

    fn start_content(&mut self, ui: &mut egui::Ui) {
        use crate::start_ui::{RecentCard, StartAct, StartInput};
        if self.recent_stale {
            self.request_recent();
        }
        let (status, settings) = self.replay.snapshot();
        // the clock of the dial moves once a second while a buffer exists; nothing is repainted otherwise
        if status.state.capturing() {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        let choices = self.replay.history_choices();
        let save_choices = self.replay.save_choices();
        let shortcut = self
            .hotkeys
            .active_binding_text(crate::hotkeys::HotkeyAction::SaveReplay);
        // thumbnails of the shown clips only (a bounded list of three); the grid's wishes are dropped when the screen changes
        if !self.args.no_thumbs {
            let list: Vec<ThumbWant> =
                self.recent
                    .iter()
                    .filter(|c| {
                        placeholder_reason(c).is_none()
                            && !self.textures.get(&c.id).is_some_and(|t| {
                                t.size == c.size_bytes && t.modified == c.modified_ms
                            })
                    })
                    .map(|c| ThumbWant {
                        id: c.id,
                        key: thumb_key(&c.uid, c.size_bytes, c.modified_ms),
                        path: c.path.clone().into(),
                    })
                    .collect();
            let sig: Vec<String> = list.iter().map(|w| w.key.clone()).collect();
            if sig != self.last_wants {
                self.thumbs.want(&list);
                self.last_wants = sig;
            }
        }
        let frame_no = self.frames_total;
        let cards: Vec<RecentCard<'_>> = self
            .recent
            .iter()
            .map(|c| {
                let tex = self
                    .textures
                    .get(&c.id)
                    .filter(|t| t.size == c.size_bytes && t.modified == c.modified_ms);
                if let Some(t) = tex {
                    t.last_used.set(frame_no);
                }
                let stem = std::path::Path::new(&c.file_name)
                    .file_stem()
                    .map_or_else(|| c.file_name.clone(), |s| s.to_string_lossy().into_owned());
                let sub = match &c.game {
                    Some(g) if !g.is_empty() => format!("{g} \u{00B7} {}", size_text(c.size_bytes)),
                    _ => size_text(c.size_bytes),
                };
                RecentCard {
                    id: c.id,
                    title: stem,
                    subtitle: sub,
                    duration: c
                        .duration_ms
                        .map(|d| crate::replay_model::fmt_clock(d.max(0) as u64))
                        .unwrap_or_default(),
                    texture: tex.map(|t| &t.handle),
                }
            })
            .collect();
        let inp = StartInput {
            status: &status,
            save_s: settings.save_s,
            history_s: settings.history_s,
            history_choices: &choices,
            save_choices: &save_choices,
            window_label: None,
            shortcut,
            recent: &cards,
            library_empty: self.recent_total == Some(0),
        };
        let acts = crate::start_ui::start_screen(ui, &mut self.start_cache, &inp);
        drop(cards);
        for a in acts {
            match a {
                StartAct::OpenLibrary | StartAct::ShowAll => {
                    self.set_screen(crate::start_ui::Screen::Library)
                }
                StartAct::OpenDetails => self.replay.open_details(),
                StartAct::OpenClip(id) => {
                    if let Some(row) = self.recent.iter().find(|r| r.id == id).cloned() {
                        self.set_screen(crate::start_ui::Screen::Library);
                        self.select(&row);
                        self.open_selected();
                    }
                }
                StartAct::RevealClip(id) => {
                    if let Some(row) = self.recent.iter().find(|r| r.id == id)
                        && let Err(e) = crate::explorer::reveal(std::path::Path::new(&row.path))
                    {
                        self.notice = Some(
                            Msg::new("notice.reveal")
                                .text("why", e.to_string())
                                .render(),
                        );
                    }
                }
                other => self.replay.start_act(&other),
            }
        }
    }
}

impl eframe::App for App {
    /// Runs before every frame and also while the window is hidden or minimised (eframe calls it after `request_repaint`, which the hotkey
    /// registrar thread sends with every trigger): global hotkeys work while MomentForge is in the background (Task 035, ADR 0067 §6).
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // the language every text of this frame is rendered in (a switch applies at the next frame; nothing else is touched)
        localization::set_current(self.language.lang());
        for (kind, fields) in self.language.take_log() {
            self.recorder.log_event(&kind, &fields);
        }
        for action in self.hotkeys.poll(ctx) {
            match action {
                crate::hotkeys::HotkeyAction::ToggleRecording => {
                    self.recorder.command(
                        crate::recorder_ui::RecCommand::Toggle,
                        crate::recorder_ui::CommandOrigin::Hotkey,
                        ctx,
                    );
                }
                // the same contract as the buttons of the Instant Replay window; the actions are registered only when Instant Replay is released
                crate::hotkeys::HotkeyAction::SaveReplay
                | crate::hotkeys::HotkeyAction::ToggleReplay => {
                    self.replay.on_hotkey(action, std::time::Instant::now());
                }
                // not implemented: never registered, so never triggered (ADR 0067 §1)
                crate::hotkeys::HotkeyAction::ToggleMicMute => {}
            }
        }
        for (kind, fields) in self.hotkeys.take_log() {
            self.recorder.log_event(&kind, &fields);
        }
        self.replay.tick(std::time::Instant::now());
        for (kind, fields) in self.replay.take_log() {
            self.recorder.log_event(&kind, &fields);
        }
        self.recorder.pump();
    }

    /// Program end: the global hotkeys are released (bounded wait) and the result goes to the event log (REQ-HKY-05).
    fn on_exit(&mut self) {
        self.hotkeys.shutdown();
        for (kind, fields) in self.hotkeys.take_log() {
            self.recorder.log_event(&kind, &fields);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        {
            // the Win32 handle of the main window: the destination of the picker's preview thumbnail (Task 044)
            use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
            let native = match frame.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => u64::try_from(h.hwnd.get()).ok(),
                _ => None,
            };
            self.recorder.set_native_window(native);
        }
        let t_start = Instant::now();
        let ctx = ui.ctx().clone();
        localization::set_current(self.language.lang());
        if self.title_lang != Some(self.language.lang()) {
            self.title_lang = Some(self.language.lang());
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(localization::t("app.title")));
        }
        // while a hotkey combination is edited, its keys are read (and consumed) here, before any other shortcut of the window sees them
        self.hotkeys.capture_keys(&ctx);
        if self.rec.on
            && let Some(l) = self.last_start
        {
            self.rec
                .intervals
                .push(t_start.duration_since(l).as_secs_f64() * 1e3);
        }
        self.last_start = Some(t_start);
        self.frames_total += 1;
        if let Some(w) = &self.watcher {
            w.set_busy(self.editor.is_open() || self.opened_path.is_some());
        }
        if self.frames_total == 1 {
            self.mem
                .push(MemPoint::capture("window_first_frame_no_data_yet"));
        }
        // 1. collect what the background threads have finished
        let dv = self.lib.data_version();
        if dv != self.data_ver_seen {
            self.views.index_changed();
            if self.last_requery.elapsed() > Duration::from_millis(400) {
                self.data_ver_seen = dv;
                if crate::winshell::local_utc_offset_min() != self.org.utc {
                    self.apply_inputs(); // the offset changed: dates and months are computed again
                }
                self.requery(false, true);
            } else {
                ctx.request_repaint_after(Duration::from_millis(400));
            }
        }
        #[cfg(test)]
        let held = self.hold_answers_for_test;
        #[cfg(not(test))]
        let held = false;
        #[cfg(test)]
        if held {
            let answers = self.q.poll();
            self.held_for_test.extend(answers);
        } else {
            for r in std::mem::take(&mut self.held_for_test) {
                self.on_response(r);
            }
        }
        if !held {
            for r in self.q.poll() {
                self.on_response(r);
            }
        }
        {
            let (query, folders, list_mode, org) =
                (&self.query, &self.folders, self.list_mode, &self.org);
            self.views.track_last((self.gen_no, list_mode), || {
                ViewSpec::from_query("", query, folders, list_mode)
                    .with_organization(
                        matches!(org.source, Source::Smart(_)),
                        org.rule.clone(),
                        org.tag,
                        org.collection,
                        org.search_notes,
                        org.group_by,
                    )
                    .with_rule_error(org.rule_error.clone())
            });
        }
        if let Some(d) = self.views.persist_due() {
            ctx.request_repaint_after(d);
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.views.flush();
            self.org.flush_note();
            self.process_acts();
        }
        self.poll_thumbs();
        self.pump_video();
        if let Some(mut sc) = self.script.take() {
            sc.tick(self, &ctx);
            self.script = Some(sc);
        }
        if let Some(mut sc) = self.rscript.take() {
            sc.tick(self, &ctx);
            self.rscript = Some(sc);
        }
        // closing the window while a save runs: ask the save to stop first (it removes its temporary file), then the window may close
        if ctx.input(|i| i.viewport().close_requested()) && self.editor.saving() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.editor.cancel_save();
            self.notice =
                Some("Trwa zapis — anulowano go; zamknij okno ponownie za chwilę.".into());
        }
        let ed = self.editor.poll();
        if let Some(c) = ed.open {
            self.open_tag += 1;
            self.open_t = Some((self.open_tag, Instant::now()));
            self.notice = None;
            self.video.send(c);
        }
        if let Some((p, codec)) = ed.open_result {
            self.open_result(&p, codec);
        }
        if let Some(dir) = ed.rescan {
            // a saved clip is a new file: a limited update of the folder it was written to (unchanged files are not probed again)
            if let Some(f) = self.folders.iter().find(|f| dir.starts_with(&f.path)) {
                self.lib.send(Cmd::ScanFolder(f.id));
            }
        }
        if self.org.day_changed() {
            self.apply_inputs(); // a relative rule ("last 7 days") is compiled again when the local day changes
        }
        // 2. draw
        self.open_dialog(ui.ctx());
        // Task 055: the bar (brand, Start / Library / Recording, settings) is on every screen; the library's own controls only on the Library
        // Task 056: opening the editor brings the Library forward (the clip is edited in its central area); after that the user may go to another screen:
        // the editor, its save and its queue go on (`poll` runs every frame) and the bar keeps a chip that leads back
        let editor_now = self.editor.is_active();
        if editor_now && !self.editor_was_active && self.screen != crate::start_ui::Screen::Library
        {
            self.set_screen(crate::start_ui::Screen::Library);
        }
        self.editor_was_active = editor_now;
        let nav_status = crate::start_ui::NavStatus {
            recording: self.recorder.activity().map(|a| {
                let key = match a.state_key {
                    "recording" => "nav.rec.recording",
                    "source-lost" => "nav.rec.source-lost",
                    "stopping" => "nav.rec.stopping",
                    _ => "nav.rec.starting",
                };
                (t(key), a.can_stop)
            }),
            editing: (editor_now && self.screen != crate::start_ui::Screen::Library).then(|| {
                t(if self.editor.saving() {
                    "nav.edit.saving"
                } else {
                    "nav.edit.open"
                })
            }),
        };
        let nav_h = crate::start_ui::nav_height(ctx.content_rect().height());
        let mut shown = self.screen;
        let brand = self.brand.clone();
        let nav_act = egui::Panel::top("nav")
            .exact_size(nav_h)
            .frame(egui::Frame::new().fill(crate::theme::BG_APP))
            .show(ui, |ui| {
                crate::start_ui::nav_bar(ui, &mut shown, brand.as_ref(), &nav_status)
            })
            .inner;
        if shown != self.screen {
            self.set_screen(shown);
        }
        match nav_act {
            Some(crate::start_ui::NavAct::Language) => self.language.toggle(),
            Some(crate::start_ui::NavAct::Hotkeys) => self.hotkeys.toggle(),
            Some(crate::start_ui::NavAct::ReplayDetails) => self.replay.toggle(),
            Some(crate::start_ui::NavAct::About) => self.about.toggle(),
            Some(crate::start_ui::NavAct::StopRecording) => {
                let _ = self.recorder.command(
                    crate::recorder_ui::RecCommand::Stop,
                    crate::recorder_ui::CommandOrigin::Button,
                    &ctx,
                );
            }
            None => {}
        }
        if self.screen == crate::start_ui::Screen::Library
            && self.lib_mode() == library_view::LibMode::Browse
        {
            let m = crate::start_ui::page_margin(ui.ctx().content_rect().width()) as i8;
            egui::Panel::top("top")
                .frame(
                    egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin {
                        left: m,
                        right: m,
                        top: 4,
                        bottom: 4,
                    }),
                )
                .show(ui, |ui| self.top_bar(ui));
        }
        if ui.ctx().input(|i| i.key_pressed(egui::Key::F1)) {
            self.about.toggle();
        }
        // Esc closes the window (Task 021, ABOUT-KEY-R); the key is consumed so it does not also reach the rest of the window
        if self.about.is_open()
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.about.toggle();
        }
        self.about.show(ui.ctx());
        if self.screen != crate::start_ui::Screen::Recording {
            self.recorder.show(ui.ctx());
        }
        self.hotkeys.show(ui.ctx());
        self.replay.show(ui.ctx());
        self.language.show(ui.ctx());
        for (kind, fields) in self.language.take_log() {
            self.recorder.log_event(&kind, &fields);
        }
        if self.screen == crate::start_ui::Screen::Library {
            self.library_screen(ui);
        } else {
            self.other_screen(ui);
        }
        // keyboard: Esc clears the ticked clips, Ctrl+A ticks the clips whose rows are loaded (never more than the bulk limit)
        if !ctx.egui_wants_keyboard_input()
            && self.lib_mode() == library_view::LibMode::Browse
            && self.screen == crate::start_ui::Screen::Library
        {
            if !self.org.multi.is_empty()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.org.clear_selection();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
                self.select_loaded();
            }
        }
        if let Some(mut ed) = self.org.editor.take() {
            let out = ed.show(&ctx, &self.org.lists.tags, &self.org.lists.collections);
            if let Some((id, name, rule)) = out.save {
                self.org.editor = Some(ed);
                self.org.acts.push(Act::SaveSmart(id, name, rule));
            } else if out.close {
                self.org_count_pending = false;
            } else {
                if let Some(r) = out.count {
                    self.org.acts.push(Act::CountRule(r));
                }
                self.org.editor = Some(ed);
            }
        }
        self.process_acts();
        if self.first_page_ms.is_none()
            && self.cards_drawn > 0
            && self.shown_gen > 0
            && self.total > 0
        {
            self.first_page_ms = MAIN_START.get().map(|t| ms_since(*t));
        }
        // thumbnails still travelling: keep a gentle repaint going so finished ones appear (no repaint when nothing is pending)
        if self.thumbs.load() != (0, 0, 0) {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        let cost = ms_since(t_start);
        self.bench_tick(&ctx, cost);
        self.review_tick(&ctx);
        self.shot_tick(&ctx);
        if self.rec.on {
            self.rec.cpu.push(cost);
            self.rec.cards.push(self.cards_drawn as f64);
        }
        let _ = &self.db_path;
    }
}

mod library_view;

#[cfg(test)]
mod tree_tests;

#[cfg(test)]
mod tests {
    use super::{clip_chars, date_text, dur_text, size_text};

    #[test]
    fn dates_are_utc_calendar_dates() {
        assert_eq!(date_text(0), "1970-01-01 00:00");
        assert_eq!(date_text(1_795_199_400_000), "2026-11-20 18:30");
        assert_eq!(
            date_text(951_782_400_000 + 86_400_000 * 59),
            "2000-04-28 00:00"
        ); // leap year
        assert_eq!(date_text(-86_400_000), "1969-12-31 00:00");
    }

    #[test]
    fn text_helpers_never_split_characters() {
        assert_eq!(clip_chars("zażółć gęślą jaźń", 8), "zażółć …");
        assert_eq!(clip_chars("試合試合試合", 3), "試合…");
        assert_eq!(clip_chars("short", 10), "short");
        assert_eq!(dur_text(Some(61_000)), "1:01");
        assert_eq!(dur_text(Some(3_725_000)), "1:02:05");
        assert_eq!(dur_text(None), "—");
        assert_eq!(size_text(5 * 1_048_576), "5 MiB");
        assert_eq!(size_text(3 * 1_073_741_824), "3.0 GiB");
        // 057: a small positive file is never "0 MiB"
        assert_eq!(size_text(798), "798 B");
        assert_eq!(size_text(2048), "2 KiB");
        assert_eq!(size_text(1_048_576), "1 MiB");
        assert_eq!(size_text(0), "0 MiB");
    }
}
