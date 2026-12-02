//! The library window: state, drawing, paging of query results, thumbnails and the built-in scripted benchmark (Phase 02-A).

use crate::thumbgen::MfThumbGenerator;
use crate::video::{self, Cmd as VCmd, Video};
use crate::{Args, MAIN_START, VRAM_DEDICATED, VRAM_SHARED};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Vec2};
use library::query::{ClipQuery, ClipRow, GameFilter, SortKey};
use library::service::{Cmd, LibraryService, QueryRequest, QueryResponse, QueryService, Wakeup};
use library::thumbs::{ThumbCache, ThumbConfig, ThumbService, ThumbWant, thumb_key};
use library::{ClipState, FolderInfo, Library, ScanOptions};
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
const CARD_W: f32 = 184.0;
const CARD_H: f32 = 156.0;
const ROW_H: f32 = 70.0;
const TILE: (u32, u32) = (library::thumbs::THUMB_W, library::thumbs::THUMB_H);
/// Bytes of one thumbnail as an RGBA texture.
const TILE_BYTES: usize = (library::thumbs::THUMB_W * library::thumbs::THUMB_H * 4) as usize;
const PREVIEW_MAX: (u32, u32) = (960, 540);
const GREY: Color32 = Color32::from_gray(150);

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

/// `123 MiB` / `1.4 GiB`.
#[must_use]
pub fn size_text(b: i64) -> String {
    let mib = b as f64 / 1_048_576.0;
    if mib >= 1024.0 {
        format!("{:.1} GiB", mib / 1024.0)
    } else {
        format!("{mib:.0} MiB")
    }
}

/// At most `n` characters (never splits a character), with an ellipsis.
#[must_use]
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
}

impl MemPoint {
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
        }
    }

    fn json(&self) -> Json {
        Json::obj([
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
    OpenLoop(usize),
    ShutdownVideo,
    Idle(f32),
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

/// The application.
pub struct App {
    args: Args,
    ctx: egui::Context,
    lib: LibraryService,
    q: QueryService,
    thumbs: ThumbService,
    video: Video,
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
    folder_sel: Option<i64>,
    only_avail: bool,
    list_mode: bool,
    add_path: String,
    /// Include sub-folders when a folder is added (default yes).
    add_recursive: bool,
    /// The native folder dialog while it is open (its own thread; polled every frame).
    picker: Option<std::sync::mpsc::Receiver<crate::winshell::Picked>>,
    confirm_remove: Option<i64>,
    game_edit: String,
    // selection / player / notices
    selected: Option<ClipRow>,
    notice: Option<String>,
    preview: Option<egui::TextureHandle>,
    open_tag: u64,
    open_t: Option<(u64, Instant)>,
    open_lat: Vec<f64>,
    seek_tag: u64,
    seek_t: Option<(u64, Instant)>,
    seek_lat: Vec<f64>,
    seek_pos: f32,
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

fn setup_fonts(ctx: &egui::Context) {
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

impl App {
    /// Opens the library and starts the services.
    ///
    /// # Errors
    /// The database or a service thread could not be started.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        args: Args,
        at_start: MemPoint,
    ) -> Result<Self, BoxErr> {
        setup_fonts(&cc.egui_ctx);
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
        let q = QueryService::start(&db_path, Some(wake))?;
        let cache = ThumbCache::open(&args.dirs.thumbs, args.thumb_disk_mib * 1_048_576)?;
        let thumbs = ThumbService::start(
            ThumbConfig::default(),
            Arc::new(cache),
            Arc::new(MfThumbGenerator),
        );
        let tex_limit = args.thumb_mem_mib * 1_048_576;
        let mut app = Self {
            ctx: cc.egui_ctx.clone(),
            lib: svc,
            q,
            thumbs,
            video: Video::new(cc.egui_ctx.clone()),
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
            folder_sel: None,
            only_avail: false,
            list_mode: false,
            add_path: String::new(),
            add_recursive: true,
            picker: None,
            confirm_remove: None,
            game_edit: String::new(),
            selected: None,
            notice: None,
            preview: None,
            open_tag: 1,
            open_t: None,
            open_lat: Vec::new(),
            seek_tag: 1_000,
            seek_t: None,
            seek_lat: Vec::new(),
            seek_pos: 0.0,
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
            grid_item_h: CARD_H,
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
        app.requery(true, true);
        app.build_bench();
        Ok(app)
    }

    // ---- queries -----------------------------------------------------------------------------------------------------------------------------

    fn requery(&mut self, reset_scroll: bool, facets: bool) {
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
        });
    }

    fn apply_inputs(&mut self) {
        let q = ClipQuery {
            sort: self.sort,
            descending: self.desc,
            folder_id: self.folder_sel,
            game: self.game_sel.clone(),
            min_size: (self.min_mib > 0).then(|| i64::from(self.min_mib) * 1_048_576),
            date_from_ms: self.date_from,
            search: self.search.trim().to_string(),
            only_available: self.only_avail,
            ..ClipQuery::default()
        };
        if q != self.query {
            self.query = q;
            self.requery(true, false);
        }
    }

    fn on_response(&mut self, r: QueryResponse) {
        self.responses += 1;
        if let Some(e) = &r.error {
            self.notice = Some(format!("Błąd zapytania do biblioteki: {e}"));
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
        if let Some(t) = r.total {
            self.total = t;
        }
        if let Some(g) = r.games {
            self.games = g;
        }
        if let Some(f) = r.folders {
            self.folders = f;
        }
        for (off, rows) in r.pages {
            let p = off / PAGE;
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
        self.selected = Some(row.clone());
        self.notice = None;
    }

    /// Opens the selected clip in the limited player, or explains why it cannot.
    fn open_selected(&mut self) {
        let Some(row) = self.selected.clone() else {
            return;
        };
        let damaged = matches!(row.meta_state, MetaState::Damaged | MetaState::Unsupported);
        let unplayable = match row.state {
            ClipState::Missing => Some("Plik nie istnieje w tym miejscu (przeniesiony lub usunięty poza aplikacją). Wpis w bibliotece zachowano.".to_string()),
            ClipState::Unavailable => Some("Folder tego klipu jest teraz niedostępny (odłączony dysk?). Wpis w bibliotece zachowano.".to_string()),
            ClipState::Available => video::unsupported_reason(row.video_codec.as_deref(), damaged),
        };
        if let Some(msg) = unplayable {
            self.video.send(VCmd::Close);
            self.notice = Some(msg);
            return;
        }
        self.notice = None;
        self.open_tag += 1;
        self.open_t = Some((self.open_tag, Instant::now()));
        self.video.send(VCmd::Open {
            path: row.path.clone(),
            max_out: PREVIEW_MAX,
            tag: self.open_tag,
        });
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
            self.notice = Some(format!("Odtwarzacz: {e}"));
        }
    }

    // ---- drawing -----------------------------------------------------------------------------------------------------------------------------

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Szukaj:");
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("nazwa pliku…")
                        .desired_width(200.0),
                )
                .changed();
            egui::ComboBox::from_id_salt("sort")
                .selected_text(format!("Sortuj: {}", self.sort.label()))
                .show_ui(ui, |ui| {
                    for k in [
                        SortKey::Date,
                        SortKey::Size,
                        SortKey::Name,
                        SortKey::Duration,
                    ] {
                        changed |= ui.selectable_value(&mut self.sort, k, k.label()).changed();
                    }
                });
            changed |= ui.checkbox(&mut self.desc, "malejąco").changed();
            ui.separator();
            let game_text = match &self.game_sel {
                GameFilter::Any => "Wszystkie gry".to_string(),
                GameFilter::NoGame => "Bez gry".to_string(),
                GameFilter::Named(n) => clip_chars(n, 24),
            };
            egui::ComboBox::from_id_salt("game")
                .selected_text(game_text)
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut self.game_sel, GameFilter::Any, "Wszystkie gry")
                        .changed();
                    for (g, n) in &self.games {
                        let (val, text) = match g {
                            Some(name) => {
                                (GameFilter::Named(name.clone()), format!("{name} ({n})"))
                            }
                            None => (GameFilter::NoGame, format!("Bez gry ({n})")),
                        };
                        changed |= ui.selectable_value(&mut self.game_sel, val, text).changed();
                    }
                });
            changed |= ui
                .add(egui::Slider::new(&mut self.min_mib, 0..=2000).text("min MiB"))
                .changed();
            let presets = [
                "Dowolna data",
                "ostatnie 7 dni",
                "ostatnie 30 dni",
                "ostatni rok",
            ];
            let before = self.date_preset;
            egui::ComboBox::from_id_salt("date")
                .selected_text(presets[self.date_preset])
                .show_ui(ui, |ui| {
                    for (i, p) in presets.iter().enumerate() {
                        ui.selectable_value(&mut self.date_preset, i, *p);
                    }
                });
            if before != self.date_preset {
                let days = [0i64, 7, 30, 365][self.date_preset];
                self.date_from = (days > 0).then(|| library::paths::now_ms() - days * 86_400_000);
                changed = true;
            }
            changed |= ui
                .checkbox(&mut self.only_avail, "tylko dostępne")
                .changed();
            ui.separator();
            ui.selectable_value(&mut self.list_mode, false, "Siatka");
            ui.selectable_value(&mut self.list_mode, true, "Lista");
            if ui
                .button("Odśwież")
                .on_hover_text(
                    "Ponownie przeskanuj wszystkie foldery (tylko zmiany są analizowane)",
                )
                .clicked()
            {
                self.lib.send(Cmd::ScanAll);
            }
        });
        if changed {
            self.apply_inputs();
        }
        let st = self.lib.status();
        ui.horizontal(|ui| {
            ui.label(format!("{} klipów w widoku", self.total));
            if let Some((_, name)) = &st.scanning {
                let p = &st.progress;
                ui.separator();
                ui.label(format!(
                    "Skanowanie „{}”: {} plików, nowe {}, zmienione {}, bez zmian {}",
                    clip_chars(name, 30),
                    p.files_seen,
                    p.new,
                    p.changed,
                    p.unchanged
                ));
                if ui.small_button("Anuluj skanowanie").clicked() {
                    self.lib.cancel_scan();
                }
            }
            if let Some(e) = &st.last_error {
                ui.colored_label(Color32::from_rgb(230, 120, 90), clip_chars(e, 100));
            }
        });
    }

    fn folder_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Foldery");
        if ui
            .selectable_label(
                self.folder_sel.is_none(),
                format!(
                    "Wszystkie klipy ({})",
                    self.folders
                        .iter()
                        .map(|f| f.clip_count)
                        .max()
                        .unwrap_or(0)
                        .max(0)
                        .max(self.total_all())
                ),
            )
            .clicked()
        {
            self.folder_sel = None;
            self.apply_inputs();
        }
        ui.separator();
        let folders = self.folders.clone();
        let mut remove: Option<i64> = None;
        egui::ScrollArea::vertical()
            .max_height(ui.available_height() - 140.0)
            .show(ui, |ui| {
                for f in &folders {
                    let title = format!("{} ({})", clip_chars(&f.display_name, 22), f.clip_count);
                    if ui
                        .selectable_label(self.folder_sel == Some(f.id), title)
                        .on_hover_text(&f.path)
                        .clicked()
                    {
                        self.folder_sel = Some(f.id);
                        self.apply_inputs();
                    }
                    ui.horizontal(|ui| {
                        ui.colored_label(GREY, f.state.label());
                        if ui.small_button("Skanuj").clicked() {
                            self.lib.send(Cmd::ScanFolder(f.id));
                        }
                        if self.confirm_remove == Some(f.id) {
                            if ui
                                .small_button("Potwierdź usunięcie z biblioteki")
                                .clicked()
                            {
                                remove = Some(f.id);
                            }
                        } else if ui
                            .small_button("Usuń z biblioteki")
                            .on_hover_text(
                                "Usuwa tylko wpisy indeksu; pliki na dysku zostają nietknięte",
                            )
                            .clicked()
                        {
                            self.confirm_remove = Some(f.id);
                        }
                    });
                    if let Some(r) = &f.last_scan_result {
                        ui.colored_label(GREY, clip_chars(r, 40));
                    }
                    ui.add_space(4.0);
                }
            });
        if let Some(id) = remove {
            self.lib.send(Cmd::RemoveFolder(id));
            self.confirm_remove = None;
            if self.folder_sel == Some(id) {
                self.folder_sel = None;
                self.apply_inputs();
            }
        }
        ui.separator();
        ui.label("Dodaj folder:");
        ui.checkbox(&mut self.add_recursive, "Z podfolderami");
        let dialog_open = self.picker.is_some();
        if ui
            .add_enabled(!dialog_open, egui::Button::new("Wybierz folder…"))
            .on_hover_text("Standardowe okno Windows; nic nie jest kopiowane ani zmieniane")
            .clicked()
        {
            self.picker = Some(crate::winshell::pick_folder(None));
        }
        if let Some(rx) = &self.picker {
            match rx.try_recv() {
                Ok(crate::winshell::Picked::Folder(path)) => {
                    self.picker = None;
                    self.lib.send(Cmd::AddFolder {
                        path,
                        recursive: self.add_recursive,
                    });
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
        ui.label("…albo wpisz ścieżkę:");
        ui.add(
            egui::TextEdit::singleline(&mut self.add_path)
                .hint_text(r"D:\Klipy")
                .desired_width(f32::INFINITY),
        );
        if ui.button("Dodaj i skanuj").clicked() && !self.add_path.trim().is_empty() {
            self.lib.send(Cmd::AddFolder {
                path: PathBuf::from(self.add_path.trim()),
                recursive: self.add_recursive,
            });
            self.add_path.clear();
        }
        ui.separator();
        ui.label("Dane aplikacji:");
        ui.colored_label(
            GREY,
            clip_chars(&self.args.dirs.root.display().to_string(), 44),
        )
        .on_hover_text(self.args.dirs.root.display().to_string());
        if ui
            .small_button("Wyczyść miniatury z dysku")
            .on_hover_text(
                "Usuwa tylko pamięć podręczną miniatur; biblioteka, ulubione i gry zostają. Miniatury powstaną ponownie.",
            )
            .clicked()
        {
            let (files, bytes) = self.thumbs.cache().clear();
            self.notice = Some(format!(
                "Wyczyszczono pamięć podręczną miniatur: {files} plików, {:.1} MiB.",
                bytes as f64 / 1_048_576.0
            ));
        }
    }

    fn total_all(&self) -> i64 {
        self.games.iter().map(|g| g.1).sum()
    }

    fn grid(&mut self, ui: &mut egui::Ui) {
        let avail_w = ui.available_width();
        let (cols, item_w, item_h) = if self.list_mode {
            (1usize, avail_w, ROW_H)
        } else {
            (((avail_w / CARD_W).floor() as usize).max(1), CARD_W, CARD_H)
        };
        self.grid_cols = cols;
        self.grid_item_h = item_h;
        let total = self.total.max(0);
        let rows = (total as usize).div_ceil(cols);
        let total_h = rows as f32 * item_h;
        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(y) = self.scroll_set.take() {
            area = area.vertical_scroll_offset(y);
        }
        let (pages, textures, failed) = (&self.pages, &self.textures, &self.failed);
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
        let mut clicked: Option<(i64, bool)> = None;
        let (mut first_idx, mut last_idx) = (i64::MAX, 0i64);
        let out = area.show_viewport(ui, |ui, viewport| {
            ui.set_height(total_h);
            let first = ((viewport.min.y / item_h).floor().max(0.0) as usize).saturating_sub(1);
            let last = (((viewport.max.y / item_h).ceil() as usize) + 1).min(rows);
            let origin = ui.min_rect().min;
            let painter = ui.painter().clone();
            for row in first..last {
                for col in 0..cols {
                    let idx = (row * cols + col) as i64;
                    if idx >= total {
                        break;
                    }
                    let rect = Rect::from_min_size(
                        origin + Vec2::new(col as f32 * item_w, row as f32 * item_h),
                        Vec2::new(item_w - 6.0, item_h - 6.0),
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
                        painter.rect_filled(rect, 4.0, Color32::from_gray(30));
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
                        selected_id == Some(clip.id),
                        list_mode,
                    );
                    let resp = ui.interact(
                        rect,
                        ui.make_persistent_id(("item", clip.id)),
                        Sense::click(),
                    );
                    if resp.clicked() || resp.double_clicked() {
                        clicked = Some((idx, resp.double_clicked()));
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
        if let Some((idx, dbl)) = clicked
            && let Some(row) = self.row(idx).cloned()
        {
            self.select(&row);
            if dbl {
                self.open_selected();
            }
        }
    }

    fn preview_panel(&mut self, ui: &mut egui::Ui) {
        let info = self.video.info();
        ui.heading("Podgląd");
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, w * 9.0 / 16.0), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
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
                    if self.selected.is_some() {
                        "kliknij „Odtwórz” lub dwukrotnie klip"
                    } else {
                        "wybierz klip"
                    },
                    FontId::proportional(13.0),
                    Color32::from_gray(120),
                );
            }
        }
        if let Some(n) = &self.notice {
            ui.colored_label(Color32::from_rgb(230, 150, 80), n);
        }
        ui.horizontal(|ui| {
            let has = self.selected.is_some();
            if ui
                .add_enabled(has && !info.open, egui::Button::new("Odtwórz klip"))
                .clicked()
            {
                self.open_selected();
            }
            let label = if info.playing {
                "Pauza"
            } else {
                "Wznów/Start"
            };
            if ui
                .add_enabled(info.open, egui::Button::new(label))
                .clicked()
            {
                self.video.send(if info.playing {
                    VCmd::Pause
                } else {
                    VCmd::Play
                });
            }
            if ui
                .add_enabled(info.open, egui::Button::new("Zamknij"))
                .clicked()
            {
                self.video.send(VCmd::Close);
            }
            ui.label(format!(
                "{:.1} / {:.1} s  ({}x{})",
                info.pos_s, info.duration_s, info.src_size.0, info.src_size.1
            ));
        });
        if info.open && info.duration_s > 0.0 {
            let mut pos = (info.pos_s / info.duration_s) as f32;
            let r = ui.add(egui::Slider::new(&mut pos, 0.0..=1.0).show_value(false));
            if r.drag_stopped() || (r.changed() && !r.dragged()) {
                self.seek_tag += 1;
                self.seek_t = Some((self.seek_tag, Instant::now()));
                self.video.send(VCmd::Seek {
                    t: (f64::from(pos) * info.duration_s * 1e7) as i64,
                    tag: self.seek_tag,
                });
            }
            ui.colored_label(
                GREY,
                "Wideo bez dźwięku, tylko H.264 (ograniczony odtwarzacz tej fazy).",
            );
        }
        ui.separator();
        let Some(c) = self.selected.clone() else {
            return;
        };
        ui.label(egui::RichText::new(clip_chars(&c.file_name, 60)).strong());
        egui::Grid::new("details").num_columns(2).show(ui, |ui| {
            let mut kv = |k: &str, v: String| {
                ui.colored_label(GREY, k);
                ui.label(v);
                ui.end_row();
            };
            kv("Ścieżka", clip_chars(&c.path, 70));
            kv("Rozmiar", size_text(c.size_bytes));
            kv("Długość", dur_text(c.duration_ms));
            kv(
                "Kontener",
                c.container.clone().unwrap_or_else(|| "—".into()),
            );
            kv(
                "Wideo",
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
                "Ścieżki audio",
                c.audio_tracks.map_or("—".into(), |n| n.to_string()),
            );
            kv(
                "Data nagrania",
                c.recorded_ms.map_or("brak w pliku".into(), date_text),
            );
            kv(
                "Data modyfikacji",
                c.modified_ms.map_or("—".into(), date_text),
            );
            kv(
                "Gra",
                c.game
                    .clone()
                    .unwrap_or_else(|| "— (brak informacji)".into()),
            );
            kv("Stan pliku", c.state.label().to_string());
            kv(
                "Metadane",
                format!(
                    "{:?}{}",
                    c.meta_state,
                    c.meta_error
                        .as_deref()
                        .map(|e| format!(" — {}", clip_chars(e, 50)))
                        .unwrap_or_default()
                ),
            );
        });
        ui.horizontal(|ui| {
            ui.label("Gra:");
            ui.add(egui::TextEdit::singleline(&mut self.game_edit).desired_width(140.0));
            if ui.button("Przypisz").clicked() {
                let g =
                    (!self.game_edit.trim().is_empty()).then(|| self.game_edit.trim().to_string());
                self.lib.send(Cmd::SetClipGame(vec![c.id], g));
            }
            if ui
                .button(if c.favorite {
                    "★ Ulubiony"
                } else {
                    "☆ Ulubiony"
                })
                .clicked()
            {
                self.lib.send(Cmd::SetFavorite(c.id, !c.favorite));
                if let Some(s) = self.selected.as_mut() {
                    s.favorite = !c.favorite;
                }
            }
        });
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
        Json::obj([
            ("meta", meta),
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
            Op::Folder => self.folder_sel = self.folders.first().map(|f| f.id),
            Op::Reset => {
                self.sort = SortKey::Date;
                self.desc = true;
                self.game_sel = GameFilter::Any;
                self.search.clear();
                self.min_mib = 0;
                self.folder_sel = None;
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
        Color32::from_rgb(40, 70, 110)
    } else {
        Color32::from_gray(34)
    };
    painter.rect_filled(rect, 4.0, bg);
    let (fg, dim) = (Color32::from_gray(225), GREY);
    let font = FontId::proportional(11.0);
    let trect = if list {
        Rect::from_min_size(
            rect.min + Vec2::new(6.0, 3.0),
            Vec2::new(TILE.0 as f32 * 0.6, TILE.1 as f32 * 0.6),
        )
    } else {
        Rect::from_min_size(
            rect.min + Vec2::new(8.0, 6.0),
            Vec2::new(TILE.0 as f32, TILE.1 as f32),
        )
    };
    if let Some(t) = tex {
        painter.image(
            t.handle.id(),
            trect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.rect_filled(trect, 2.0, Color32::from_gray(52));
        painter.text(
            trect.center(),
            Align2::CENTER_CENTER,
            reason.unwrap_or("ładowanie…"),
            FontId::proportional(10.5),
            dim,
        );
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
        if let Some(b) = status_badge(c) {
            painter.text(
                Pos2::new(x0, rect.min.y + 44.0),
                Align2::LEFT_TOP,
                b,
                font,
                Color32::from_rgb(230, 150, 80),
            );
        }
    } else {
        painter.text(
            rect.min + Vec2::new(8.0, 100.0),
            Align2::LEFT_TOP,
            clip_chars(&c.file_name, 28),
            font.clone(),
            fg,
        );
        painter.text(
            rect.min + Vec2::new(8.0, 114.0),
            Align2::LEFT_TOP,
            format!(
                "{} · {} · {}",
                dur_text(c.duration_ms),
                size_text(c.size_bytes),
                clip_chars(&game, 14)
            ),
            font.clone(),
            dim,
        );
        let line3 = status_badge(c).map_or(date, ToString::to_string);
        painter.text(
            rect.min + Vec2::new(8.0, 128.0),
            Align2::LEFT_TOP,
            line3,
            font,
            if status_badge(c).is_some() {
                Color32::from_rgb(230, 150, 80)
            } else {
                dim
            },
        );
        if c.favorite {
            painter.text(
                rect.right_top() + Vec2::new(-6.0, 4.0),
                Align2::RIGHT_TOP,
                "★",
                FontId::proportional(13.0),
                Color32::from_rgb(240, 200, 60),
            );
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let t_start = Instant::now();
        let ctx = ui.ctx().clone();
        if self.rec.on
            && let Some(l) = self.last_start
        {
            self.rec
                .intervals
                .push(t_start.duration_since(l).as_secs_f64() * 1e3);
        }
        self.last_start = Some(t_start);
        self.frames_total += 1;
        if self.frames_total == 1 {
            self.mem
                .push(MemPoint::capture("window_first_frame_no_data_yet"));
        }
        // 1. collect what the background threads have finished
        let dv = self.lib.data_version();
        if dv != self.data_ver_seen {
            if self.last_requery.elapsed() > Duration::from_millis(400) {
                self.data_ver_seen = dv;
                self.requery(false, true);
            } else {
                ctx.request_repaint_after(Duration::from_millis(400));
            }
        }
        for r in self.q.poll() {
            self.on_response(r);
        }
        self.poll_thumbs();
        self.pump_video();
        // 2. draw
        egui::Panel::top("top").show(ui, |ui| self.top_bar(ui));
        egui::Panel::left("folders")
            .default_size(230.0)
            .show(ui, |ui| self.folder_panel(ui));
        egui::Panel::right("preview")
            .default_size(440.0)
            .show(ui, |ui| self.preview_panel(ui));
        egui::CentralPanel::default().show(ui, |ui| self.grid(ui));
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
        if self.rec.on {
            self.rec.cpu.push(cost);
            self.rec.cards.push(self.cards_drawn as f64);
        }
        let _ = &self.db_path;
    }
}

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
    }
}
