//! The egui application of the UI performance proof of concept and its built-in benchmark script (Task 008, P01-H). EXPERIMENTAL.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Vec2};
use mf_harness::json::Json;
use playback_poc::sysinfo;
use windows::Win32::Graphics::Dxgi::IDXGIAdapter1;

use crate::Args;
use crate::data::{self, Clip, GAMES, Query, SortKey};
use crate::thumbs::{TH, TILE_BYTES, TW, Thumbs};
use crate::video::{Cmd, Video};

const CARD_W: f32 = 176.0;
const CARD_H: f32 = 142.0;
const PREVIEW_MAX: (u32, u32) = (960, 540);

// ---------------------------------------------------------------------------------------------------------------------------------------------
// statistics
// ---------------------------------------------------------------------------------------------------------------------------------------------

fn pct(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    sorted[(((sorted.len() - 1) as f64) * p).round() as usize]
}

fn stats(v: &[f64]) -> Json {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    Json::obj([
        ("n", Json::UInt(n as u64)),
        (
            "mean",
            Json::Num(if n == 0 {
                f64::NAN
            } else {
                s.iter().sum::<f64>() / n as f64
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

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// benchmark script
// ---------------------------------------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Step {
    LibSetup(usize),
    WaitFirstVisible,
    WaitThumbs,
    Scroll(&'static str),
    Fling,
    Ops,
    Clicks(usize),
    Mem(String),
    VideoOpen(String, &'static str),
    VideoPlay(f32),
    VideoPause(usize),
    VideoSeeks(usize, bool),
    VideoSwitch(usize),
    VideoResize,
    VideoMinimize,
    VideoClose,
    Idle(&'static str, f32, bool),
    BadFiles,
    OpenCloseLoop(usize),
}

#[derive(Debug, Default)]
struct StepState {
    started: bool,
    begun: Option<Instant>,
    t0: Option<Instant>,
    k: usize,
    samples: Vec<f64>,
    aux: Vec<f64>,
    flag: bool,
    unix0: u64,
    frames0: u64,
    n_extra: u64,
    marks: Vec<(String, f64)>,
    rng: u64,
}

#[derive(Debug, Default)]
struct Bench {
    steps: VecDeque<Step>,
    cur: Option<Step>,
    st: StepState,
    results: Vec<Json>,
    n_current: usize,
    done: bool,
    deadline: Option<Instant>,
}

/// Per-frame recording (UI intervals and CPU cost of the `ui` call).
#[derive(Debug, Default)]
struct Rec {
    on: bool,
    intervals: Vec<f64>,
    cpu: Vec<f64>,
    cards: Vec<f64>,
}

#[derive(Debug, Default)]
struct VideoRec {
    on: bool,
    readback: Vec<f64>,
    upload: Vec<f64>,
    ready_to_uploaded: Vec<f64>,
    frames: u64,
}

pub struct App {
    args: Args,
    clips: Vec<Clip>,
    order: Vec<u32>,
    view: Vec<u32>,
    sort: SortKey,
    desc: bool,
    game: Option<u8>,
    min_size: u32,
    search: String,
    thumbs: Thumbs,
    video: Video,
    preview: Option<egui::TextureHandle>,
    selected: Option<u32>,
    sample_files: Vec<String>,
    ranges: [(f32, f32); 3],
    sel_range: Option<usize>,
    gains: [f32; 8],
    mutes: [bool; 8],
    // measurement state
    last_start: Option<Instant>,
    frames_total: u64,
    frames_no_input: u64,
    rec: Rec,
    vrec: VideoRec,
    scroll_set: Option<f32>,
    scroll_y: f32,
    content_h: f32,
    viewport_h: f32,
    cards_drawn: usize,
    visible_ids: Vec<u32>,
    last_cols: usize,
    bench: Bench,
    adapter: Option<IDXGIAdapter1>,
    wgpu_info: String,
    inject: Option<(u32, Instant)>,
    click_lat: Vec<f64>,
    click_wait_end: Option<Instant>,
    expect: Option<(u64, Instant, Option<u32>, bool)>,
    seek_lat: Vec<f64>,
    seek_wrong: usize,
    seek_tag: u64,
    open_tag: u64,
    open_t: Option<(u64, Instant)>,
    open_lat: Vec<f64>,
    video_error_seen: Option<String>,
    started: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Args) -> Self {
        setup_fonts(&cc.egui_ctx);
        if args.ppp > 0.0 {
            cc.egui_ctx.set_pixels_per_point(args.ppp);
        }
        let wgpu_info = cc.wgpu_render_state.as_ref().map_or_else(
            || "none".to_string(),
            |r| {
                let i = r.adapter.get_info();
                format!("{} / {:?} / {:?}", i.name, i.backend, i.device_type)
            },
        );
        let adapter = capture_poc::gpuinfo::find_adapter(args.luid.as_deref()).ok();
        let thumbs = Thumbs::new(
            args.atlas.clone(),
            args.cache_mib * 1024 * 1024,
            args.thumb_delay_ms,
        )
        .expect("thumbnail atlas");
        let video = Video::start(cc.egui_ctx.clone(), args.luid.clone()).expect("player thread");
        let mut sample_files = Vec::new();
        for f in [
            &args.video[..],
            "main_h264_4a.mp4",
            "second_h264_2a.mp4",
            "main_h264_1a.mp4",
        ] {
            let p = args.media.join(f);
            if p.exists() {
                sample_files.push(p.to_string_lossy().to_string());
            }
        }
        let n0 = args.sizes.first().copied().unwrap_or(1000);
        let clips = data::generate(n0, args.seed);
        let order = data::sorted_order(&clips, SortKey::Date, true);
        let view = order.clone();
        let mut app = Self {
            args,
            clips,
            order,
            view,
            sort: SortKey::Date,
            desc: true,
            game: None,
            min_size: 0,
            search: String::new(),
            thumbs,
            video,
            preview: None,
            selected: None,
            sample_files,
            ranges: [(0.08, 0.18), (0.40, 0.55), (0.72, 0.80)],
            sel_range: None,
            gains: [1.0; 8],
            mutes: [false; 8],
            last_start: None,
            frames_total: 0,
            frames_no_input: 0,
            rec: Rec::default(),
            vrec: VideoRec::default(),
            scroll_set: None,
            scroll_y: 0.0,
            content_h: 0.0,
            viewport_h: 600.0,
            cards_drawn: 0,
            visible_ids: Vec::new(),
            last_cols: 1,
            bench: Bench::default(),
            adapter,
            wgpu_info,
            inject: None,
            click_lat: Vec::new(),
            click_wait_end: None,
            expect: None,
            seek_lat: Vec::new(),
            seek_wrong: 0,
            seek_tag: 1_000,
            open_tag: 1,
            open_t: None,
            open_lat: Vec::new(),
            video_error_seen: None,
            started: Instant::now(),
        };
        app.build_bench();
        app
    }

    fn build_bench(&mut self) {
        let mut s: VecDeque<Step> = VecDeque::new();
        let sizes = if self.args.sizes.is_empty() {
            vec![100, 1000, 5000, 10_000, 50_000]
        } else {
            self.args.sizes.clone()
        };
        let main = self
            .args
            .media
            .join(&self.args.video)
            .to_string_lossy()
            .to_string();
        let second = self
            .args
            .media
            .join("second_h264_2a.mp4")
            .to_string_lossy()
            .to_string();
        for what in self.args.bench.clone() {
            match what.as_str() {
                "lib" => {
                    for n in &sizes {
                        s.push_back(Step::Mem(format!("before_{n}")));
                        s.push_back(Step::LibSetup(*n));
                        s.push_back(Step::WaitFirstVisible);
                        s.push_back(Step::WaitThumbs);
                        s.push_back(Step::Scroll("cold"));
                        s.push_back(Step::Mem(format!("after_cold_scroll_{n}")));
                        s.push_back(Step::Scroll("warm"));
                        s.push_back(Step::Fling);
                        s.push_back(Step::Clicks(20));
                        s.push_back(Step::Ops);
                        s.push_back(Step::Mem(format!("after_{n}")));
                    }
                }
                "video" => {
                    s.push_back(Step::LibSetup(1000));
                    s.push_back(Step::WaitFirstVisible);
                    s.push_back(Step::VideoOpen(main.clone(), "open"));
                    s.push_back(Step::Mem("video_open".into()));
                    s.push_back(Step::VideoPlay(self.args.play_secs));
                    s.push_back(Step::VideoPause(3));
                    s.push_back(Step::VideoSeeks(20, true));
                    s.push_back(Step::VideoSeeks(20, false));
                    s.push_back(Step::VideoSwitch(10));
                    s.push_back(Step::VideoOpen(main.clone(), "reopen"));
                    s.push_back(Step::VideoResize);
                    s.push_back(Step::VideoMinimize);
                    s.push_back(Step::Mem("video_end".into()));
                    s.push_back(Step::VideoClose);
                    let _ = &second;
                }
                "idle" => {
                    s.push_back(Step::LibSetup(1000));
                    s.push_back(Step::WaitFirstVisible);
                    s.push_back(Step::WaitThumbs);
                    s.push_back(Step::Idle("library_open_idle", self.args.idle_secs, false));
                    s.push_back(Step::VideoOpen(main.clone(), "open"));
                    s.push_back(Step::Idle("clip_open_paused", self.args.idle_secs, false));
                    s.push_back(Step::Idle(
                        "minimized_clip_paused",
                        self.args.idle_secs,
                        true,
                    ));
                    s.push_back(Step::VideoClose);
                    s.push_back(Step::Idle("clip_closed_idle", self.args.idle_secs, false));
                }
                "stab" => {
                    s.push_back(Step::LibSetup(1000));
                    s.push_back(Step::WaitFirstVisible);
                    s.push_back(Step::Mem("stab_start".into()));
                    s.push_back(Step::BadFiles);
                    s.push_back(Step::OpenCloseLoop(20));
                    s.push_back(Step::Mem("stab_end".into()));
                }
                _ => {}
            }
        }
        self.bench.steps = s;
    }

    fn bench_active(&self) -> bool {
        !self.args.bench.is_empty() && !self.bench.done
    }

    fn mem_json(&self, label: &str) -> Json {
        let (ded, sh) = self
            .adapter
            .as_ref()
            .and_then(sysinfo::gpu_memory)
            .unwrap_or((0, 0));
        Json::obj([
            ("kind", Json::str("mem")),
            ("label", Json::str(label)),
            ("t_s", Json::Num(self.started.elapsed().as_secs_f64())),
            (
                "private_mib",
                Json::Num(sysinfo::private_bytes() as f64 / 1_048_576.0),
            ),
            (
                "working_set_mib",
                Json::Num(sysinfo::working_set() as f64 / 1_048_576.0),
            ),
            ("handles", Json::UInt(u64::from(sysinfo::handles()))),
            ("vram_dedicated_mib", Json::Num(ded as f64 / 1_048_576.0)),
            ("vram_shared_mib", Json::Num(sh as f64 / 1_048_576.0)),
            ("clips", Json::UInt(self.clips.len() as u64)),
            ("view", Json::UInt(self.view.len() as u64)),
            (
                "thumb_cache_mib",
                Json::Num(self.thumbs.cache_bytes() as f64 / 1_048_576.0),
            ),
            (
                "thumb_cache_items",
                Json::UInt(self.thumbs.cache_len() as u64),
            ),
            (
                "thumb_pending",
                Json::UInt(self.thumbs.pending_len() as u64),
            ),
            (
                "cards_drawn_last_frame",
                Json::UInt(self.cards_drawn as u64),
            ),
        ])
    }

    fn rec_stats(&self) -> Json {
        let cpu = &self.rec.cpu;
        let iv = &self.rec.intervals;
        let over = |v: &[f64], lim: f64| v.iter().filter(|x| **x > lim).count() as u64;
        Json::obj([
            ("frames", Json::UInt(iv.len() as u64 + 1)),
            ("interval_ms", stats(iv)),
            ("ui_cpu_ms", stats(cpu)),
            ("intervals_over_33ms", Json::UInt(over(iv, 33.4))),
            ("intervals_over_50ms", Json::UInt(over(iv, 50.0))),
            ("intervals_over_100ms", Json::UInt(over(iv, 100.0))),
            ("cards_drawn", stats(&self.rec.cards)),
        ])
    }

    fn rec_begin(&mut self) {
        self.rec = Rec {
            on: true,
            ..Rec::default()
        };
    }

    fn rec_end(&mut self) -> Json {
        self.rec.on = false;
        self.rec_stats()
    }

    fn apply_view(&mut self) {
        let q = Query {
            text: self.search.to_lowercase(),
            game: self.game,
            min_size_mb: self.min_size,
        };
        self.view = data::filter(&self.clips, &self.order, &q);
    }

    fn resort(&mut self) {
        self.order = data::sorted_order(&self.clips, self.sort, self.desc);
        self.apply_view();
    }

    fn select(&mut self, id: u32) {
        self.selected = Some(id);
        if self.sample_files.is_empty() {
            return;
        }
        let path = self.sample_files[id as usize % self.sample_files.len()].clone();
        self.open_clip(path, false);
    }

    fn open_clip(&mut self, path: String, read_ids: bool) {
        self.open_tag += 1;
        self.open_t = Some((self.open_tag, Instant::now()));
        self.video.send(Cmd::Open {
            path,
            max_out: PREVIEW_MAX,
            read_ids,
            tag: self.open_tag,
        });
    }

    /// Takes the newest frame, uploads it, records timings.
    fn pump_video(&mut self, ctx: &egui::Context) {
        if let Some(f) = self.video.take_frame() {
            let t0 = Instant::now();
            let img = egui::ColorImage::from_rgba_unmultiplied(
                [f.size.0 as usize, f.size.1 as usize],
                &f.rgba,
            );
            match self.preview.as_mut() {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => {
                    self.preview =
                        Some(ctx.load_texture("preview", img, egui::TextureOptions::LINEAR))
                }
            }
            let upload = ms_since(t0);
            let done = Instant::now();
            if self.vrec.on {
                self.vrec.readback.push(f.readback_ms);
                self.vrec.upload.push(upload);
                self.vrec
                    .ready_to_uploaded
                    .push(done.duration_since(f.ready).as_secs_f64() * 1e3);
                self.vrec.frames += 1;
            }
            if let Some((tag, t)) = self.open_t
                && f.tag == tag
            {
                self.open_lat
                    .push(done.duration_since(t).as_secs_f64() * 1e3);
                self.open_t = None;
            }
            if let Some((tag, t, expect_id, _)) = self.expect
                && f.tag == tag
            {
                self.seek_lat
                    .push(done.duration_since(t).as_secs_f64() * 1e3);
                if let (Some(e), Some(got)) = (expect_id, f.id)
                    && e != got
                {
                    self.seek_wrong += 1;
                }
                self.expect = None;
            }
        }
        let info = self.video.info();
        if let Some(e) = info.error {
            self.video_error_seen = Some(e);
        }
    }

    // ---- drawing -----------------------------------------------------------------------------------------------------------------------------
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Szukaj:");
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("nazwa lub gra…")
                    .desired_width(220.0),
            );
            let mut changed = r.changed();
            egui::ComboBox::from_id_salt("sort")
                .selected_text(match self.sort {
                    SortKey::Name => "Nazwa",
                    SortKey::Date => "Data",
                    SortKey::Size => "Rozmiar",
                    SortKey::Duration => "Długość",
                })
                .show_ui(ui, |ui| {
                    for (k, n) in [
                        (SortKey::Name, "Nazwa"),
                        (SortKey::Date, "Data"),
                        (SortKey::Size, "Rozmiar"),
                        (SortKey::Duration, "Długość"),
                    ] {
                        if ui.selectable_value(&mut self.sort, k, n).changed() {
                            self.resort();
                        }
                    }
                });
            if ui.checkbox(&mut self.desc, "malejąco").changed() {
                self.resort();
            }
            egui::ComboBox::from_id_salt("game")
                .selected_text(self.game.map_or("Wszystkie gry", |g| GAMES[g as usize]))
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(&mut self.game, None, "Wszystkie gry")
                        .changed()
                    {
                        changed = true;
                    }
                    for (i, n) in GAMES.iter().enumerate() {
                        if ui
                            .selectable_value(&mut self.game, Some(i as u8), *n)
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
            if ui
                .add(egui::Slider::new(&mut self.min_size, 0..=3000).text("min MiB"))
                .changed()
            {
                changed = true;
            }
            if changed {
                self.apply_view();
            }
            ui.separator();
            ui.label(format!("{} / {} klipów", self.view.len(), self.clips.len()));
        });
    }

    fn grid(&mut self, ui: &mut egui::Ui) {
        let avail_w = ui.available_width();
        let cols = ((avail_w / CARD_W).floor() as usize).max(1);
        self.last_cols = cols;
        let rows = self.view.len().div_ceil(cols);
        let total_h = rows as f32 * CARD_H;
        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(y) = self.scroll_set.take() {
            area = area.vertical_scroll_offset(y);
        }
        let mut drawn = 0usize;
        let mut visible: Vec<u32> = Vec::new();
        let mut clicked: Option<u32> = None;
        let out = area.show_viewport(ui, |ui, viewport| {
            ui.set_height(total_h);
            let first = ((viewport.min.y / CARD_H).floor().max(0.0) as usize).saturating_sub(1);
            let last = (((viewport.max.y / CARD_H).ceil() as usize) + 1).min(rows);
            let origin = ui.min_rect().min;
            let painter = ui.painter().clone();
            let (bg, fg, dim) = (
                Color32::from_gray(34),
                Color32::from_gray(225),
                Color32::from_gray(150),
            );
            for row in first..last {
                for col in 0..cols {
                    let idx = row * cols + col;
                    let Some(&cid) = self.view.get(idx) else {
                        break;
                    };
                    let rect = Rect::from_min_size(
                        origin + Vec2::new(col as f32 * CARD_W, row as f32 * CARD_H),
                        Vec2::new(CARD_W - 6.0, CARD_H - 6.0),
                    );
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    drawn += 1;
                    visible.push(cid);
                    let c = &self.clips[cid as usize];
                    let sel = self.selected == Some(cid);
                    painter.rect_filled(
                        rect,
                        4.0,
                        if sel {
                            Color32::from_rgb(40, 70, 110)
                        } else {
                            bg
                        },
                    );
                    let trect = Rect::from_min_size(
                        rect.min + Vec2::new(8.0, 6.0),
                        Vec2::new(TW as f32, TH as f32),
                    );
                    if let Some(t) = self.thumbs.get(cid) {
                        painter.image(
                            t.id(),
                            trect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        painter.rect_filled(trect, 2.0, Color32::from_gray(52));
                    }
                    let font = FontId::proportional(11.0);
                    let name = if c.name.len() > 26 {
                        &c.name[..26]
                    } else {
                        &c.name
                    };
                    painter.text(
                        rect.min + Vec2::new(8.0, 100.0),
                        Align2::LEFT_TOP,
                        name,
                        font.clone(),
                        fg,
                    );
                    if sel {
                        painter.text(
                            rect.right_top() + Vec2::new(-6.0, 4.0),
                            Align2::RIGHT_TOP,
                            format!("#{} {}", c.id, &data::date_text(c.ts)[..10]),
                            font.clone(),
                            fg,
                        );
                    }
                    painter.text(
                        rect.min + Vec2::new(8.0, 114.0),
                        Align2::LEFT_TOP,
                        format!("{}  {} MiB", GAMES[c.game as usize], c.size_mb),
                        font.clone(),
                        dim,
                    );
                    painter.text(
                        rect.min + Vec2::new(8.0, 126.0),
                        Align2::LEFT_TOP,
                        format!(
                            "{}x{}@{} {} {}:{:02} f{}",
                            c.w,
                            c.h,
                            c.fps,
                            ["H264", "HEVC", "AV1"][c.codec as usize % 3],
                            c.dur_s / 60,
                            c.dur_s % 60,
                            c.folder
                        ),
                        font,
                        dim,
                    );
                    let resp =
                        ui.interact(rect, ui.make_persistent_id(("card", cid)), Sense::click());
                    if resp.clicked() {
                        clicked = Some(cid);
                    }
                }
            }
        });
        self.scroll_y = out.state.clamped_offset().y;
        self.content_h = total_h;
        self.viewport_h = out.inner_rect.height();
        self.cards_drawn = drawn;
        self.visible_ids = visible;
        if let Some(c) = clicked {
            self.select(c);
        }
    }

    fn preview_panel(&mut self, ui: &mut egui::Ui) {
        let info = self.video.info();
        ui.heading("Podgląd");
        if let Some(e) = &info.error {
            ui.colored_label(Color32::from_rgb(230, 120, 90), format!("Błąd: {e}"));
        }
        let w = ui.available_width();
        let h = w * 9.0 / 16.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
        if let Some(t) = &self.preview
            && info.open
        {
            let sz = t.size_vec2();
            let s = (rect.width() / sz.x).min(rect.height() / sz.y);
            let r = Rect::from_center_size(rect.center(), sz * s);
            ui.painter().image(
                t.id(),
                r,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else if !info.open {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "wybierz klip",
                FontId::proportional(14.0),
                Color32::from_gray(120),
            );
        }
        ui.horizontal(|ui| {
            let label = if info.playing { "Pauza" } else { "Odtwarzaj" };
            if ui
                .add_enabled(info.open, egui::Button::new(label))
                .clicked()
            {
                self.video
                    .send(if info.playing { Cmd::Pause } else { Cmd::Play });
            }
            if ui
                .add_enabled(info.open, egui::Button::new("Zamknij"))
                .clicked()
            {
                self.video.send(Cmd::Close);
            }
            ui.label(format!("{:.1} / {:.1} s", info.pos_s, info.duration_s));
        });
        // timeline with example ranges (synthetic; no editing model)
        let (tl, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::click_and_drag());
        let p = ui.painter();
        p.rect_filled(tl, 3.0, Color32::from_gray(40));
        for (i, (a, b)) in self.ranges.iter().enumerate() {
            let r = Rect::from_min_max(
                Pos2::new(tl.min.x + a * tl.width(), tl.min.y + 6.0),
                Pos2::new(tl.min.x + b * tl.width(), tl.max.y - 6.0),
            );
            let col = if self.sel_range == Some(i) {
                Color32::from_rgb(240, 180, 60)
            } else {
                Color32::from_rgb(70, 140, 200)
            };
            p.rect_filled(r, 2.0, col);
        }
        if info.duration_s > 0.0 {
            let x = tl.min.x + (info.pos_s / info.duration_s) as f32 * tl.width();
            p.line_segment(
                [Pos2::new(x, tl.min.y), Pos2::new(x, tl.max.y)],
                egui::Stroke::new(2.0, Color32::WHITE),
            );
        }
        if info.open
            && info.duration_s > 0.0
            && (resp.dragged() || resp.clicked() || resp.drag_stopped())
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let f = ((pos.x - tl.min.x) / tl.width()).clamp(0.0, 1.0);
            let hit = self.ranges.iter().position(|(a, b)| f >= *a && f <= *b);
            if resp.clicked() {
                self.sel_range = hit;
            }
            self.seek_tag += 1;
            self.video.send(Cmd::Seek {
                t: (f as f64 * info.duration_s * 1e7) as i64,
                accurate: resp.drag_stopped() || resp.clicked(),
                tag: self.seek_tag,
            });
        }
        ui.separator();
        ui.label(format!(
            "Ścieżki audio ({}; tożsamość z kontenera):",
            info.tracks.len()
        ));
        for (i, name) in info.tracks.iter().enumerate().take(8) {
            ui.horizontal(|ui| {
                ui.label(name);
                if ui
                    .add(egui::Slider::new(&mut self.gains[i], 0.0..=2.0).show_value(false))
                    .changed()
                {
                    self.video.send(Cmd::Gain(i, self.gains[i]));
                }
                if ui.checkbox(&mut self.mutes[i], "wycisz").changed() {
                    self.video.send(Cmd::Mute(i, self.mutes[i]));
                }
            });
        }
        ui.separator();
        ui.small(format!("render: {}", self.wgpu_info));
        ui.small(format!(
            "dekoder: {} · klatki GPU/RAM: {}/{} · odrzucone: {}",
            info.adapter, info.gpu_frames, info.sys_frames, info.dropped_late
        ));
    }

    // ---- bench ---------------------------------------------------------------------------------------------------------------------------------
    fn finish_step(&mut self, j: Json) {
        eprintln!(
            "[bench {:.1}s] done: {:?}",
            self.started.elapsed().as_secs_f64(),
            self.bench.cur
        );
        self.bench.results.push(j);
        self.bench.cur = None;
        self.bench.st = StepState::default();
        self.write_results(); // partial results survive a stuck step
    }

    fn bench_tick(&mut self, ctx: &egui::Context) {
        if !self.bench_active() {
            return;
        }
        if self.bench.cur.is_none() {
            match self.bench.steps.pop_front() {
                Some(s) => self.bench.cur = Some(s),
                None => {
                    self.bench.done = true;
                    self.write_results();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            }
        }
        let step = self.bench.cur.clone().expect("current step");
        let now = Instant::now();
        let first = !self.bench.st.started;
        self.bench.st.started = true;
        if first {
            self.bench.st.begun = Some(now);
            eprintln!(
                "[bench {:.1}s] start: {:?}",
                self.started.elapsed().as_secs_f64(),
                step
            );
        }
        // hard limit per step: a stuck step is recorded and skipped, the script never hangs
        if self
            .bench
            .st
            .begun
            .is_some_and(|b| b.elapsed() > Duration::from_secs(90))
        {
            let j = Json::obj([
                ("kind", Json::str("step_timeout_90s")),
                ("step", Json::str(format!("{step:?}"))),
            ]);
            self.finish_step(j);
            ctx.request_repaint();
            return;
        }
        let keep = |ctx: &egui::Context| ctx.request_repaint();
        match step {
            Step::Mem(label) => {
                let j = self.mem_json(&label);
                self.finish_step(j);
                keep(ctx);
            }
            Step::LibSetup(n) => {
                let t0 = Instant::now();
                self.clips = data::generate(n, self.args.seed);
                let gen_ms = ms_since(t0);
                let t1 = Instant::now();
                self.order = data::sorted_order(&self.clips, SortKey::Date, true);
                self.search.clear();
                self.game = None;
                self.min_size = 0;
                self.sort = SortKey::Date;
                self.desc = true;
                self.apply_view();
                let build_ms = ms_since(t1);
                self.thumbs.clear();
                self.scroll_set = Some(0.0);
                self.bench.n_current = n;
                self.bench.st.t0 = Some(Instant::now());
                self.thumbs.uploaded = 0;
                let j = Json::obj([
                    ("kind", Json::str("lib_setup")),
                    ("n", Json::UInt(n as u64)),
                    ("generate_ms", Json::Num(gen_ms)),
                    ("sort_and_view_ms", Json::Num(build_ms)),
                ]);
                self.bench.results.push(j);
                self.bench.cur = None;
                self.bench.st = StepState::default();
                self.bench.st.t0 = Some(Instant::now());
                keep(ctx);
                self.bench.deadline = Some(Instant::now());
            }
            Step::WaitFirstVisible => {
                if first {
                    self.bench.st.t0 = self.bench.deadline.or(Some(now));
                }
                self.bench.st.k += 1;
                if self.cards_drawn > 0 && self.bench.st.k >= 2 {
                    let ms = ms_since(self.bench.st.t0.unwrap_or(now));
                    let j = Json::obj([
                        ("kind", Json::str("lib_first_visible")),
                        ("n", Json::UInt(self.bench.n_current as u64)),
                        ("ms_from_setup", Json::Num(ms)),
                        ("cards_drawn", Json::UInt(self.cards_drawn as u64)),
                    ]);
                    self.bench.st.t0 = None;
                    self.finish_step(j);
                }
                keep(ctx);
            }
            Step::WaitThumbs => {
                if first {
                    // origin = the moment of the library setup (cold cache), not the start of this wait
                    self.bench.st.t0 = self.bench.deadline.or(Some(now));
                }
                let have = self
                    .visible_ids
                    .iter()
                    .filter(|id| self.thumbs.get(**id).is_some())
                    .count();
                let want = self.visible_ids.len();
                let timeout = ms_since(self.bench.st.t0.unwrap_or(now)) > 10_000.0;
                if (want > 0 && have * 10 >= want * 9) || timeout {
                    let j = Json::obj([
                        ("kind", Json::str("lib_thumbs_ready")),
                        ("n", Json::UInt(self.bench.n_current as u64)),
                        ("ms", Json::Num(ms_since(self.bench.st.t0.unwrap_or(now)))),
                        ("visible", Json::UInt(want as u64)),
                        ("loaded", Json::UInt(have as u64)),
                        ("timeout", Json::Bool(timeout)),
                    ]);
                    self.finish_step(j);
                }
                keep(ctx);
            }
            Step::Scroll(label) => {
                let secs = f64::from(self.args.scroll_secs);
                if first {
                    self.bench.st.t0 = Some(now);
                    self.bench.st.aux = vec![
                        self.thumbs
                            .stats
                            .loaded
                            .load(std::sync::atomic::Ordering::Relaxed)
                            as f64,
                        self.thumbs
                            .stats
                            .cancelled
                            .load(std::sync::atomic::Ordering::Relaxed)
                            as f64,
                        self.thumbs.uploaded as f64,
                    ];
                    self.rec_begin();
                }
                let t = ms_since(self.bench.st.t0.unwrap_or(now)) / 1e3;
                let span = f64::from((self.content_h - self.viewport_h).max(1.0));
                let speed = 3000.0; // px/s: about 20 rows per second
                let x = (t * speed) % (2.0 * span);
                let y = if x < span { x } else { 2.0 * span - x };
                self.scroll_set = Some(y as f32);
                if t >= secs {
                    let st = self.rec_end();
                    let a = &self.bench.st.aux;
                    let j = Json::obj([
                        ("kind", Json::str("lib_scroll")),
                        ("pass", Json::str(label)),
                        ("n", Json::UInt(self.bench.n_current as u64)),
                        ("secs", Json::Num(secs)),
                        ("speed_px_s", Json::Num(speed)),
                        ("frames", st),
                        (
                            "thumbs_loaded",
                            Json::Num(
                                self.thumbs
                                    .stats
                                    .loaded
                                    .load(std::sync::atomic::Ordering::Relaxed)
                                    as f64
                                    - a[0],
                            ),
                        ),
                        (
                            "thumbs_cancelled",
                            Json::Num(
                                self.thumbs
                                    .stats
                                    .cancelled
                                    .load(std::sync::atomic::Ordering::Relaxed)
                                    as f64
                                    - a[1],
                            ),
                        ),
                        (
                            "textures_uploaded",
                            Json::Num(self.thumbs.uploaded as f64 - a[2]),
                        ),
                        (
                            "cache_mib",
                            Json::Num(self.thumbs.cache_bytes() as f64 / 1_048_576.0),
                        ),
                        (
                            "evicted_total",
                            Json::UInt(
                                self.thumbs
                                    .stats
                                    .evicted
                                    .load(std::sync::atomic::Ordering::Relaxed),
                            ),
                        ),
                        (
                            "queue_overflow_total",
                            Json::UInt(
                                self.thumbs
                                    .stats
                                    .queue_overflow
                                    .load(std::sync::atomic::Ordering::Relaxed),
                            ),
                        ),
                        (
                            "pending_at_end",
                            Json::UInt(self.thumbs.pending_len() as u64),
                        ),
                    ]);
                    self.finish_step(j);
                }
                keep(ctx);
            }
            Step::Fling => {
                if first {
                    self.bench.st.t0 = Some(now);
                    self.bench.st.rng = self.args.seed | 1;
                    self.bench.st.aux = vec![
                        self.thumbs
                            .stats
                            .cancelled
                            .load(std::sync::atomic::Ordering::Relaxed)
                            as f64,
                        self.thumbs
                            .stats
                            .loaded
                            .load(std::sync::atomic::Ordering::Relaxed)
                            as f64,
                    ];
                    self.rec_begin();
                }
                let r = &mut self.bench.st.rng;
                *r ^= *r << 13;
                *r ^= *r >> 7;
                *r ^= *r << 17;
                let span = (self.content_h - self.viewport_h).max(1.0);
                self.scroll_set = Some((*r % 10_000) as f32 / 10_000.0 * span);
                if ms_since(self.bench.st.t0.unwrap_or(now)) >= 3000.0 {
                    let st = self.rec_end();
                    let a = &self.bench.st.aux;
                    let j = Json::obj([
                        ("kind", Json::str("lib_fling_random_jumps_every_frame")),
                        ("n", Json::UInt(self.bench.n_current as u64)),
                        ("frames", st),
                        (
                            "thumbs_cancelled",
                            Json::Num(
                                self.thumbs
                                    .stats
                                    .cancelled
                                    .load(std::sync::atomic::Ordering::Relaxed)
                                    as f64
                                    - a[0],
                            ),
                        ),
                        (
                            "thumbs_loaded",
                            Json::Num(
                                self.thumbs
                                    .stats
                                    .loaded
                                    .load(std::sync::atomic::Ordering::Relaxed)
                                    as f64
                                    - a[1],
                            ),
                        ),
                        (
                            "pending_at_end",
                            Json::UInt(self.thumbs.pending_len() as u64),
                        ),
                        (
                            "queue_overflow_total",
                            Json::UInt(
                                self.thumbs
                                    .stats
                                    .queue_overflow
                                    .load(std::sync::atomic::Ordering::Relaxed),
                            ),
                        ),
                    ]);
                    self.finish_step(j);
                }
                keep(ctx);
            }
            Step::Clicks(n) => {
                if first {
                    self.click_lat.clear();
                }
                if self.inject.is_none() && self.click_wait_end.is_none() {
                    if self.bench.st.k >= n {
                        let j = Json::obj([
                            ("kind", Json::str("lib_click_latency")),
                            ("n", Json::UInt(self.bench.n_current as u64)),
                            (
                                "note",
                                Json::str(
                                    "synthetic click injected into the frame loop; time from injection to the END of the UI frame that handles it (CPU side). NOT OS input-to-display latency",
                                ),
                            ),
                            ("ms", stats(&self.click_lat)),
                        ]);
                        self.finish_step(j);
                        keep(ctx);
                        return;
                    }
                    if let Some(&id) = self
                        .visible_ids
                        .get(self.bench.st.k * 7 % self.visible_ids.len().max(1))
                    {
                        self.inject = Some((id, Instant::now()));
                        self.bench.st.k += 1;
                    }
                }
                keep(ctx);
            }
            Step::Ops => {
                let clips = &self.clips;
                let mut rows: Vec<Json> = Vec::new();
                for (name, key, desc) in [
                    ("sort_name", SortKey::Name, false),
                    ("sort_date", SortKey::Date, true),
                    ("sort_size", SortKey::Size, true),
                    ("sort_duration", SortKey::Duration, true),
                ] {
                    let mut v = Vec::new();
                    for _ in 0..3 {
                        let t = Instant::now();
                        let o = data::sorted_order(clips, key, desc);
                        v.push(ms_since(t));
                        std::hint::black_box(&o);
                    }
                    rows.push(Json::obj([("op", Json::str(name)), ("ms", stats(&v))]));
                }
                let order = data::sorted_order(clips, SortKey::Date, true);
                for (name, q) in [
                    (
                        "filter_game",
                        Query {
                            game: Some(3),
                            ..Query::default()
                        },
                    ),
                    (
                        "filter_min_size_500",
                        Query {
                            min_size_mb: 500,
                            ..Query::default()
                        },
                    ),
                    (
                        "search_titan",
                        Query {
                            text: "titan".into(),
                            ..Query::default()
                        },
                    ),
                    (
                        "search_2024-1",
                        Query {
                            text: "2024-1".into(),
                            ..Query::default()
                        },
                    ),
                    (
                        "search_no_match",
                        Query {
                            text: "zzzzzz".into(),
                            ..Query::default()
                        },
                    ),
                    (
                        "search_plus_filter",
                        Query {
                            text: "rally".into(),
                            game: Some(0),
                            min_size_mb: 100,
                        },
                    ),
                ] {
                    let mut v = Vec::new();
                    let mut hits = 0;
                    for _ in 0..3 {
                        let t = Instant::now();
                        let r = data::filter(clips, &order, &q);
                        v.push(ms_since(t));
                        hits = r.len();
                    }
                    rows.push(Json::obj([
                        ("op", Json::str(name)),
                        ("hits", Json::UInt(hits as u64)),
                        ("ms", stats(&v)),
                    ]));
                }
                let j = Json::obj([
                    ("kind", Json::str("lib_ops")),
                    ("n", Json::UInt(self.bench.n_current as u64)),
                    ("ops", Json::Arr(rows)),
                ]);
                self.finish_step(j);
                keep(ctx);
            }
            Step::VideoOpen(path, label) => {
                if first {
                    self.open_lat.clear();
                    self.video_error_seen = None;
                    self.vrec = VideoRec {
                        on: false,
                        ..VideoRec::default()
                    };
                    self.open_clip(path, true);
                    self.bench.st.t0 = Some(now);
                }
                if !self.open_lat.is_empty()
                    || self.video_error_seen.is_some()
                    || ms_since(self.bench.st.t0.unwrap_or(now)) > 15_000.0
                {
                    let info = self.video.info();
                    let j = Json::obj([
                        ("kind", Json::str("video_open")),
                        ("label", Json::str(label)),
                        (
                            "open_to_first_frame_in_ui_ms",
                            self.open_lat.first().map_or(Json::Null, |v| Json::Num(*v)),
                        ),
                        ("open_on_player_thread_ms", Json::Num(info.open_ms)),
                        (
                            "source",
                            Json::str(format!("{}x{}", info.src_size.0, info.src_size.1)),
                        ),
                        (
                            "preview",
                            Json::str(format!("{}x{}", info.out_size.0, info.out_size.1)),
                        ),
                        ("duration_s", Json::Num(info.duration_s)),
                        (
                            "audio_tracks",
                            Json::Arr(info.tracks.iter().map(|t| Json::str(t.clone())).collect()),
                        ),
                        (
                            "error",
                            self.video_error_seen.clone().map_or(Json::Null, Json::str),
                        ),
                        ("adapter", Json::str(info.adapter)),
                    ]);
                    self.finish_step(j);
                }
                keep(ctx);
            }
            Step::VideoPlay(secs) => {
                if first {
                    self.video.send(Cmd::Play);
                    self.bench.st.t0 = Some(now);
                    self.vrec = VideoRec {
                        on: true,
                        ..VideoRec::default()
                    };
                    self.rec_begin();
                    self.bench.st.aux = vec![
                        self.video.info().dropped_late as f64,
                        self.video.info().presented as f64,
                    ];
                    self.bench.st.unix0 = unix_ms();
                }
                let t = ms_since(self.bench.st.t0.unwrap_or(now)) / 1e3;
                // 5..15 s: filter / search churn on the 1000-clip library while the video plays
                let churn = t >= 5.0 && t < f64::from(secs) - 5.0;
                if churn && (t * 2.0) as usize != self.bench.st.k {
                    self.bench.st.k = (t * 2.0) as usize;
                    self.game = if self.bench.st.k.is_multiple_of(2) {
                        Some((self.bench.st.k % 24) as u8)
                    } else {
                        None
                    };
                    self.search = if self.bench.st.k.is_multiple_of(3) {
                        "a".into()
                    } else {
                        String::new()
                    };
                    self.apply_view();
                    self.scroll_set = Some(0.0);
                }
                if t >= f64::from(secs) {
                    if self.game.is_some() || !self.search.is_empty() {
                        self.game = None;
                        self.search.clear();
                        self.apply_view();
                    }
                    let st = self.rec_end();
                    self.vrec.on = false;
                    let info = self.video.info();
                    let a = self.bench.st.aux.clone();
                    let j = Json::obj([
                        ("kind", Json::str("video_play")),
                        ("secs", Json::Num(f64::from(secs))),
                        ("ui_frames", st),
                        ("video_frames_uploaded", Json::UInt(self.vrec.frames)),
                        (
                            "video_fps_uploaded",
                            Json::Num(self.vrec.frames as f64 / f64::from(secs)),
                        ),
                        (
                            "frames_presented_by_player",
                            Json::Num(info.presented as f64 - a[1]),
                        ),
                        ("dropped_late", Json::Num(info.dropped_late as f64 - a[0])),
                        (
                            "mailbox_overwritten_total",
                            Json::UInt(info.mailbox_overwritten),
                        ),
                        ("readback_ms_gpu_to_cpu", stats(&self.vrec.readback)),
                        ("upload_ms_cpu_to_gpu", stats(&self.vrec.upload)),
                        ("ready_to_uploaded_ms", stats(&self.vrec.ready_to_uploaded)),
                        ("decode_gpu_frames", Json::UInt(info.gpu_frames)),
                        ("decode_sysmem_frames", Json::UInt(info.sys_frames)),
                        (
                            "window_unix_ms",
                            Json::Arr(vec![Json::UInt(self.bench.st.unix0), Json::UInt(unix_ms())]),
                        ),
                        (
                            "churn_window_s",
                            Json::str("5..(secs-5): game/search filter changes every 500 ms"),
                        ),
                    ]);
                    self.finish_step(j);
                }
                keep(ctx);
            }
            Step::VideoPause(n) => {
                if first {
                    self.video.send(Cmd::Pause);
                    self.bench.st.t0 = Some(now);
                    self.bench.st.k = 0;
                    self.vrec = VideoRec {
                        on: true,
                        ..VideoRec::default()
                    };
                }
                // pause 1 s, resume, record resume -> next frame; repeat n times
                let t = ms_since(self.bench.st.t0.unwrap_or(now));
                if !self.bench.st.flag && t >= 1000.0 {
                    self.bench.st.flag = true;
                    self.bench.st.t0 = Some(now);
                    self.vrec.frames = 0;
                    self.video.send(Cmd::Play);
                } else if self.bench.st.flag && (self.vrec.frames >= 3 || t > 2000.0) {
                    if self.vrec.frames > 0 {
                        self.bench.st.samples.push(t);
                    }
                    self.bench.st.flag = false;
                    self.bench.st.k += 1;
                    self.video.send(Cmd::Pause);
                    self.bench.st.t0 = Some(now);
                    if self.bench.st.k >= n {
                        self.vrec.on = false;
                        let j = Json::obj([
                            ("kind", Json::str("video_pause_resume")),
                            (
                                "note",
                                Json::str(
                                    "time from Play until 3 frames reached the UI texture (includes 2 frame periods)",
                                ),
                            ),
                            ("ms_to_three_frames", stats(&self.bench.st.samples)),
                        ]);
                        self.finish_step(j);
                    }
                }
                keep(ctx);
            }
            Step::VideoSeeks(n, accurate) => {
                if first {
                    self.video.send(Cmd::Pause);
                    self.seek_lat.clear();
                    self.seek_wrong = 0;
                    self.bench.st.rng = self.args.seed ^ 0xABCD | 1;
                }
                if self.expect.is_none() && ms_since(self.bench.st.t0.unwrap_or(now)) >= 0.0 {
                    if self.bench.st.k >= n {
                        let j = Json::obj([
                            ("kind", Json::str("video_seek_end_to_end")),
                            ("accurate", Json::Bool(accurate)),
                            ("n", Json::UInt(n as u64)),
                            ("ms_request_to_frame_in_ui_texture", stats(&self.seek_lat)),
                            (
                                "wrong_frames_by_id_strip",
                                Json::UInt(self.seek_wrong as u64),
                            ),
                        ]);
                        self.finish_step(j);
                        keep(ctx);
                        return;
                    }
                    let r = &mut self.bench.st.rng;
                    *r ^= *r << 13;
                    *r ^= *r >> 7;
                    *r ^= *r << 17;
                    let info = self.video.info();
                    let fps = 60.0;
                    let kmax = ((info.duration_s - 4.0).max(10.0) * fps) as u64;
                    let k = 120 + *r % kmax;
                    let target = (k as f64 + 0.25) / fps;
                    self.seek_tag += 1;
                    self.expect = Some((
                        self.seek_tag,
                        Instant::now(),
                        accurate.then_some(k as u32),
                        accurate,
                    ));
                    self.video.send(Cmd::Seek {
                        t: (target * 1e7) as i64,
                        accurate,
                        tag: self.seek_tag,
                    });
                    self.bench.st.k += 1;
                    self.bench.st.t0 = Some(now);
                } else if ms_since(self.bench.st.t0.unwrap_or(now)) > 5000.0
                    && self.expect.is_some()
                {
                    self.expect = None; // lost: counted as a missing sample
                    self.bench.st.k += 1;
                }
                keep(ctx);
            }
            Step::VideoSwitch(n) => {
                if first {
                    self.open_lat.clear();
                    self.bench.st.k = 0;
                    self.bench.st.flag = false;
                }
                let files = self.sample_files.clone();
                if files.len() < 2 {
                    let j = Json::obj([
                        ("kind", Json::str("video_switch")),
                        ("skipped", Json::str("fewer than two sample files")),
                    ]);
                    self.finish_step(j);
                    return;
                }
                if !self.bench.st.flag {
                    let p = files[self.bench.st.k % files.len()].clone();
                    self.open_clip(p, false);
                    self.bench.st.flag = true;
                    self.bench.st.t0 = Some(now);
                } else if self.open_t.is_none()
                    || ms_since(self.bench.st.t0.unwrap_or(now)) > 10_000.0
                {
                    self.bench.st.flag = false;
                    self.bench.st.k += 1;
                    if self.bench.st.k >= n {
                        let j = Json::obj([
                            ("kind", Json::str("video_switch")),
                            ("n", Json::UInt(n as u64)),
                            ("ms_open_to_first_frame_in_ui", stats(&self.open_lat)),
                        ]);
                        self.finish_step(j);
                    }
                }
                keep(ctx);
            }
            Step::VideoResize => {
                const SIZES: [(f32, f32); 4] = [
                    (1000.0, 700.0),
                    (1600.0, 900.0),
                    (900.0, 600.0),
                    (1360.0, 820.0),
                ];
                if first {
                    self.video.send(Cmd::Play);
                    self.bench.st.t0 = Some(now);
                    self.rec_begin();
                    self.bench.st.k = 0;
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
                        SIZES[0].0, SIZES[0].1,
                    )));
                }
                let seg = (ms_since(self.bench.st.t0.unwrap_or(now)) / 1500.0) as usize;
                if seg != self.bench.st.k && seg < SIZES.len() {
                    self.bench.st.k = seg;
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
                        SIZES[seg].0,
                        SIZES[seg].1,
                    )));
                }
                if seg >= SIZES.len() {
                    let st = self.rec_end();
                    self.video.send(Cmd::Pause);
                    let j = Json::obj([
                        ("kind", Json::str("video_resize_while_playing")),
                        (
                            "sizes",
                            Json::str("1000x700, 1600x900, 900x600, 1360x820; 1.5 s each"),
                        ),
                        ("frames", st),
                    ]);
                    self.finish_step(j);
                }
                keep(ctx);
            }
            Step::VideoMinimize => {
                if first {
                    self.video.send(Cmd::Play);
                    self.bench.st.t0 = Some(now);
                    self.bench.st.frames0 = self.frames_total;
                    self.vrec = VideoRec {
                        on: true,
                        ..VideoRec::default()
                    };
                    self.bench.st.unix0 = unix_ms();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    restore_later(ctx, Duration::from_millis(2500));
                }
                let t = ms_since(self.bench.st.t0.unwrap_or(now));
                if !self.bench.st.flag && t >= 2500.0 {
                    self.bench.st.flag = true;
                    self.bench.st.aux = vec![
                        (self.frames_total - self.bench.st.frames0) as f64,
                        self.vrec.frames as f64,
                    ];
                    self.bench.st.frames0 = self.frames_total;
                    self.bench.st.t0 = Some(now);
                    self.vrec.frames = 0;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                } else if self.bench.st.flag && (self.vrec.frames >= 5 || t > 4000.0) {
                    self.video.send(Cmd::Pause);
                    self.vrec.on = false;
                    let j = Json::obj([
                        ("kind", Json::str("video_minimize_restore")),
                        (
                            "ui_frames_while_minimized_2.5s",
                            Json::Num(self.bench.st.aux[0]),
                        ),
                        (
                            "video_frames_uploaded_while_minimized",
                            Json::Num(self.bench.st.aux[1]),
                        ),
                        ("restore_to_5_video_frames_ms", Json::Num(t)),
                        (
                            "window_unix_ms",
                            Json::Arr(vec![Json::UInt(self.bench.st.unix0), Json::UInt(unix_ms())]),
                        ),
                    ]);
                    self.finish_step(j);
                }
                keep(ctx);
            }
            Step::VideoClose => {
                self.video.send(Cmd::Close);
                self.preview = None;
                let j = Json::obj([("kind", Json::str("video_close"))]);
                self.finish_step(j);
                keep(ctx);
            }
            Step::Idle(label, secs, minimized) => {
                // SETTLE first (1.5 s, frames reported separately: the tail of whatever happened before, e.g. the last thumbnails), then COUNT for `secs`.
                const SETTLE_MS: f64 = 1500.0;
                if first {
                    self.bench.st.t0 = Some(now);
                    self.bench.st.frames0 = self.frames_total; // frames during the settle period
                    self.bench.st.flag = false;
                    if minimized {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        // a minimized window is not redrawn, so the script cannot wake itself: a helper thread restores it
                        restore_later(
                            ctx,
                            Duration::from_millis((SETTLE_MS + f64::from(secs) * 1e3) as u64 + 50),
                        );
                    }
                    ctx.request_repaint_after(Duration::from_millis(SETTLE_MS as u64));
                    return;
                }
                if !self.bench.st.flag {
                    let t = ms_since(self.bench.st.t0.unwrap_or(now));
                    if t >= SETTLE_MS - 5.0 {
                        self.bench.st.flag = true;
                        self.bench.st.aux =
                            vec![(self.frames_total - self.bench.st.frames0) as f64];
                        self.bench.st.frames0 = self.frames_total;
                        self.bench.st.n_extra = self.frames_no_input;
                        self.bench.st.unix0 = unix_ms();
                        self.bench.st.samples.clear();
                        self.bench.st.t0 = Some(now); // start of the counted window
                        ctx.request_repaint_after(Duration::from_secs_f32(secs));
                    } else {
                        ctx.request_repaint_after(Duration::from_secs_f64(
                            ((SETTLE_MS - t) / 1e3).max(0.001),
                        ));
                    }
                    return;
                }
                if self.bench.st.samples.len() < 64 {
                    self.bench
                        .st
                        .samples
                        .push(ms_since(self.bench.st.t0.unwrap_or(now)));
                }
                if ms_since(self.bench.st.t0.unwrap_or(now)) >= f64::from(secs) * 1e3 - 5.0 {
                    let frames = self.frames_total - self.bench.st.frames0;
                    let frames_no_input = self.frames_no_input - self.bench.st.n_extra;
                    if minimized {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    }
                    let j = Json::obj([
                        ("kind", Json::str("idle")),
                        ("state", Json::str(label)),
                        ("secs", Json::Num(f64::from(secs))),
                        ("settle_ms", Json::Num(SETTLE_MS)),
                        ("ui_frames_during_settle", Json::Num(self.bench.st.aux[0])),
                        ("ui_frames_rendered", Json::UInt(frames)),
                        (
                            "ui_frames_without_input_events",
                            Json::UInt(frames_no_input),
                        ),
                        (
                            "frame_times_ms_from_window_start",
                            Json::Arr(
                                self.bench
                                    .st
                                    .samples
                                    .iter()
                                    .map(|v| Json::Num(*v))
                                    .collect(),
                            ),
                        ),
                        (
                            "window_unix_ms",
                            Json::Arr(vec![Json::UInt(self.bench.st.unix0), Json::UInt(unix_ms())]),
                        ),
                    ]);
                    self.finish_step(j);
                    keep(ctx);
                } else {
                    // a spurious frame (anything but our own wake-up) re-arms ONE wake-up for the remaining time; no periodic ticking
                    let left = f64::from(secs) * 1e3 - ms_since(self.bench.st.t0.unwrap_or(now));
                    ctx.request_repaint_after(Duration::from_secs_f64((left / 1e3).max(0.001)));
                }
            }
            Step::BadFiles => {
                let media = self.args.media.clone();
                let bad = media.join("bad");
                let cases: Vec<(String, String)> = vec![
                    (
                        "missing".into(),
                        bad.join("does-not-exist.mp4").to_string_lossy().to_string(),
                    ),
                    (
                        "empty".into(),
                        bad.join("empty.mp4").to_string_lossy().to_string(),
                    ),
                    (
                        "garbage".into(),
                        bad.join("garbage.mp4").to_string_lossy().to_string(),
                    ),
                    (
                        "truncated".into(),
                        bad.join("truncated_half.mp4").to_string_lossy().to_string(),
                    ),
                    (
                        "corrupt_middle".into(),
                        bad.join("corrupt_middle.mp4").to_string_lossy().to_string(),
                    ),
                    (
                        "hevc_not_decodable_by_mf".into(),
                        media.join("hevc_2a.mp4").to_string_lossy().to_string(),
                    ),
                    (
                        "good_after_errors".into(),
                        media.join(&self.args.video).to_string_lossy().to_string(),
                    ),
                ];
                if first {
                    self.bench.st.k = 0;
                    self.bench.st.flag = false;
                    self.rec_begin();
                    self.bench.st.marks.clear();
                }
                let k = self.bench.st.k;
                if k >= cases.len() {
                    let st = self.rec_end();
                    let rows: Vec<Json> = self
                        .bench
                        .st
                        .marks
                        .iter()
                        .map(|(n, v)| {
                            Json::obj([
                                ("case", Json::str(n.clone())),
                                ("ms_to_result", Json::Num(*v)),
                            ])
                        })
                        .collect();
                    let j = Json::obj([
                        ("kind", Json::str("stability_bad_files")),
                        ("cases", Json::Arr(rows)),
                        ("ui_frames_during", st),
                    ]);
                    self.finish_step(j);
                    keep(ctx);
                    return;
                }
                if !self.bench.st.flag {
                    self.video_error_seen = None;
                    self.open_lat.clear();
                    self.open_clip(cases[k].1.clone(), false);
                    self.bench.st.flag = true;
                    self.bench.st.t0 = Some(now);
                } else {
                    let done = self.video_error_seen.is_some() || !self.open_lat.is_empty();
                    let t = ms_since(self.bench.st.t0.unwrap_or(now));
                    if done || t > 10_000.0 {
                        let verdict = match (&self.video_error_seen, self.open_lat.is_empty()) {
                            (Some(e), _) => {
                                format!("error shown: {}", e.chars().take(80).collect::<String>())
                            }
                            (None, false) => "opened".to_string(),
                            _ => "TIMEOUT (UI stayed responsive)".to_string(),
                        };
                        self.bench
                            .st
                            .marks
                            .push((format!("{} -> {verdict}", cases[k].0), t));
                        self.bench.st.flag = false;
                        self.bench.st.k += 1;
                    }
                }
                keep(ctx);
            }
            Step::OpenCloseLoop(n) => {
                if first {
                    self.bench.st.k = 0;
                    self.bench.st.flag = false;
                    self.rec_begin();
                    self.open_lat.clear();
                    self.bench.st.aux = vec![
                        sysinfo::private_bytes() as f64,
                        f64::from(sysinfo::handles()),
                    ];
                }
                let good = self
                    .args
                    .media
                    .join(&self.args.video)
                    .to_string_lossy()
                    .to_string();
                if self.bench.st.k >= n {
                    let st = self.rec_end();
                    let j = Json::obj([
                        ("kind", Json::str("stability_open_close_loop")),
                        ("cycles", Json::UInt(n as u64)),
                        ("open_to_first_frame_in_ui_ms", stats(&self.open_lat)),
                        (
                            "private_mib_before_after",
                            Json::Arr(vec![
                                Json::Num(self.bench.st.aux[0] / 1_048_576.0),
                                Json::Num(sysinfo::private_bytes() as f64 / 1_048_576.0),
                            ]),
                        ),
                        (
                            "handles_before_after",
                            Json::Arr(vec![
                                Json::Num(self.bench.st.aux[1]),
                                Json::UInt(u64::from(sysinfo::handles())),
                            ]),
                        ),
                        ("ui_frames_during", st),
                    ]);
                    self.finish_step(j);
                    keep(ctx);
                    return;
                }
                if !self.bench.st.flag {
                    self.open_t = None;
                    self.open_clip(good, false);
                    self.bench.st.flag = true;
                    self.bench.st.t0 = Some(now);
                } else if self.open_t.is_none()
                    || ms_since(self.bench.st.t0.unwrap_or(now)) > 8000.0
                {
                    self.video.send(Cmd::Close);
                    self.preview = None;
                    self.bench.st.flag = false;
                    self.bench.st.k += 1;
                }
                keep(ctx);
            }
        }
    }

    fn write_results(&self) {
        let meta = Json::obj([
            ("kind", Json::str("meta")),
            ("wgpu_adapter_backend", Json::str(self.wgpu_info.clone())),
            ("egui_eframe", Json::str("0.37.0")),
            (
                "pixels_per_point_override",
                Json::Num(f64::from(self.args.ppp)),
            ),
            ("cache_limit_mib", Json::UInt(self.args.cache_mib as u64)),
            ("thumb_delay_ms", Json::UInt(self.args.thumb_delay_ms)),
            ("thumb_tile_bytes", Json::UInt(TILE_BYTES as u64)),
            ("card_px", Json::str(format!("{CARD_W}x{CARD_H}"))),
            (
                "preview_max",
                Json::str(format!("{}x{}", PREVIEW_MAX.0, PREVIEW_MAX.1)),
            ),
            ("seed", Json::UInt(self.args.seed)),
            (
                "bench",
                Json::Arr(
                    self.args
                        .bench
                        .iter()
                        .map(|b| Json::str(b.clone()))
                        .collect(),
                ),
            ),
            (
                "run_wall_s",
                Json::Num(self.started.elapsed().as_secs_f64()),
            ),
            (
                "capture_worker_or_encoder_started",
                Json::str(
                    "no: no capture, encoder or recording code is linked into this binary (only playback_poc media, mixer and sysinfo)",
                ),
            ),
        ]);
        let mut all = vec![meta];
        all.extend(self.bench.results.iter().map(|j| match j {
            Json::Obj(v) => Json::Obj(v.clone()),
            other => other.clone(),
        }));
        let doc = Json::obj([("results", Json::Arr(all))]);
        if let Some(p) = &self.args.out {
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(p, doc.pretty());
        } else {
            println!("{}", doc.pretty());
        }
    }
}

/// Restores the window after `after` from a helper thread (egui does not run `ui` while the window is minimized, so the benchmark script cannot do it).
fn restore_later(ctx: &egui::Context, after: Duration) {
    let c = ctx.clone();
    let _ = std::thread::Builder::new()
        .name("mf-ui-restore".into())
        .spawn(move || {
            std::thread::sleep(after);
            c.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            c.request_repaint();
        });
}

fn setup_fonts(ctx: &egui::Context) {
    // No bundled fonts (licences OFL/Ubuntu would enter the dependency list): the system UI font is loaded at run time.
    let mut fonts = egui::FontDefinitions::default();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    for (name, file, families) in [
        ("segoe", "segoeui.ttf", vec![egui::FontFamily::Proportional]),
        ("consolas", "consola.ttf", vec![egui::FontFamily::Monospace]),
    ] {
        if let Ok(bytes) = std::fs::read(std::path::Path::new(&windir).join("Fonts").join(file)) {
            fonts.font_data.insert(
                name.to_string(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            for f in families {
                fonts
                    .families
                    .entry(f)
                    .or_default()
                    .insert(0, name.to_string());
            }
        }
    }
    ctx.set_fonts(fonts);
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
        // frames that were NOT caused by an input event (mouse move, key, click...): what the toolkit/application renders on its own
        if !ctx.input(|i| !i.events.is_empty() || i.pointer.is_moving()) {
            self.frames_no_input += 1;
        }
        // watchdog for the bench itself
        if self.bench_active() && self.started.elapsed() > Duration::from_secs(1500) {
            self.bench.done = true;
            self.write_results();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.pump_video(&ctx);
        egui::Panel::top("top").show(ui, |ui| self.top_bar(ui));
        egui::Panel::right("preview")
            .default_size(500.0)
            .show(ui, |ui| self.preview_panel(ui));
        egui::CentralPanel::default().show(ui, |ui| self.grid(ui));
        // visible items -> loader (priority: top-left first); uploads are limited per frame
        let ids = self.visible_ids.clone();
        self.thumbs.want(&ids);
        self.thumbs.poll(&ctx, 8);
        if self.bench.n_current == 0 && self.bench_active() {
            self.bench.n_current = self.clips.len();
        }
        // injected click (bench): handled exactly like a real click
        if let Some((id, t)) = self.inject.take() {
            self.select(id);
            self.click_wait_end = Some(t);
        }
        self.bench_tick(&ctx);
        let cost = ms_since(t_start);
        if let Some(t) = self.click_wait_end.take() {
            self.click_lat.push(ms_since(t));
        }
        if self.rec.on {
            self.rec.cpu.push(cost);
            self.rec.cards.push(self.cards_drawn as f64);
        }
    }
}
