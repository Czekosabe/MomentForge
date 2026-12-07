//! Scripted self-test of the editor in the real window (`mf-library --editor-selftest FILE --out results.json [--no-audio]`, Phase 04-A).
//!
//! It opens FILE (a SYNTHETIC clip in a folder created for the run — the save writes next to the source) in the editor, adds ranges, drags a
//! boundary, undoes/redoes, plays the joined selection in the real player, saves it joined and as separate clips, closes everything and writes
//! measured facts. It checks what a person would see (the playhead never dwells in a rejected part; the UI keeps drawing while the save runs) and
//! records durations and resource counters; verification of the written files is done by the independent checker of the scenario script.
//! A step that does not reach its goal in time records a FAIL with the reason; nothing is retried or relaxed.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use edit_core::edl::SaveMode;
use edit_core::fastcut::SnapPolicy;
use edit_core::time::Time;
use eframe::egui;
use mf_harness::json::Json;

use crate::app::{App, MemPoint};
use crate::editor_ui::ClipRef;
use crate::video::Cmd as VCmd;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Start,
    WaitOpen,
    Edit,
    Seek,
    WaitSeek,
    /// Task 022: a series of exact seeks in the editor window (`MF_EDITOR_SEEKS=s1,s2,...`), instead of the editing script.
    SeekSeries,
    WaitSeekSeries,
    Play,
    Shot,
    SaveJoined,
    WaitJoined,
    SaveSeparate,
    WaitSeparate,
    SaveExact,
    WaitExact,
    Close,
    CycleStart,
    CycleWait,
    CycleSettle,
    Done,
}

/// Frame-interval statistics of one phase.
#[derive(Debug, Default, Clone)]
struct Frames(Vec<f64>);

impl Frames {
    fn json(&self) -> Json {
        let mut v = self.0.clone();
        v.sort_by(f64::total_cmp);
        let at = |p: f64| {
            v.get(((v.len() as f64 - 1.0) * p).round() as usize)
                .copied()
                .unwrap_or(0.0)
        };
        Json::obj([
            ("frames", Json::UInt(v.len() as u64)),
            ("p50_ms", Json::Num(at(0.5))),
            ("p95_ms", Json::Num(at(0.95))),
            ("max_ms", Json::Num(v.last().copied().unwrap_or(0.0))),
        ])
    }
}

/// `MF_EDITOR_SEEKS=s1,s2,...` -> (valid targets in seconds, whether any entry was invalid or the variable yielded nothing).
fn parse_seek_env() -> (Vec<f64>, bool) {
    let Ok(v) = std::env::var("MF_EDITOR_SEEKS") else {
        return (Vec::new(), false);
    };
    let tokens: Vec<&str> = v.split(',').map(str::trim).collect();
    let ok: Vec<f64> = tokens
        .iter()
        .filter_map(|x| x.parse::<f64>().ok())
        .filter(|t| t.is_finite() && *t >= 0.0)
        .collect();
    let invalid = ok.len() != tokens.len() || ok.is_empty();
    (ok, invalid)
}

/// The script's state.
pub struct Script {
    file: PathBuf,
    out: Option<PathBuf>,
    step: Step,
    step_at: Instant,
    began: Instant,
    last_frame: Instant,
    frames: Frames,
    phases: Vec<(String, Json)>,
    checks: Vec<(String, bool, String)>,
    mem: Vec<MemPoint>,
    samples: Vec<(f64, f64)>,
    seek_target_s: f64,
    seek_sent: Option<Instant>,
    save_started: Option<Instant>,
    save_frames: Frames,
    closed_once: bool,
    warmup_frames: u32,
    cycles: u32,
    shot: bool,
    cycle: u32,
    clip: Option<ClipRef>,
    shot_done: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Seconds: range 1 `(a0, b0)` and range 2 `(a1, b1)`; the start of range 2 is then dragged 1 s earlier.
    r: (u32, u32, u32, u32),
    /// Task 022: targets (seconds) of the seek series, the next one to send, the measured rows.
    seek_targets: Vec<f64>,
    seek_idx: usize,
    seek_rows: Vec<Json>,
    /// `MF_EDITOR_SEEKS` was set but had an entry that is not a non-negative number (the run must say so, not quietly measure less).
    seek_env_invalid: bool,
}

impl Script {
    /// A script for `file`; the JSON goes to `out` (or stdout when absent).
    #[must_use]
    pub fn new(
        file: PathBuf,
        out: Option<PathBuf>,
        ranges: Option<&str>,
        cycles: u32,
        shot: bool,
    ) -> Self {
        let r = ranges
            .and_then(|s| {
                let v: Vec<u32> = s
                    .split(['-', ','])
                    .filter_map(|x| x.trim().parse().ok())
                    .collect();
                (v.len() == 4 && v[0] < v[1] && v[1] + 2 <= v[2] && v[2] < v[3])
                    .then(|| (v[0], v[1], v[2], v[3]))
            })
            .unwrap_or((1, 3, 6, 8));
        let now = Instant::now();
        Self {
            file,
            out,
            step: Step::Start,
            step_at: now,
            began: now,
            last_frame: now,
            frames: Frames::default(),
            phases: Vec::new(),
            checks: Vec::new(),
            mem: vec![MemPoint::capture("selftest_start")],
            samples: Vec::new(),
            seek_target_s: 0.0,
            seek_sent: None,
            save_started: None,
            save_frames: Frames::default(),
            closed_once: false,
            warmup_frames: 0,
            shot_done: None,
            r,
            cycles,
            shot,
            cycle: 0,
            clip: None,
            seek_targets: parse_seek_env().0,
            seek_idx: 0,
            seek_rows: Vec::new(),
            seek_env_invalid: parse_seek_env().1,
        }
    }

    fn check(&mut self, id: &str, ok: bool, detail: impl Into<String>) {
        self.checks.push((id.to_string(), ok, detail.into()));
    }

    fn go(&mut self, s: Step) {
        self.step = s;
        self.step_at = Instant::now();
    }

    fn full_preview(&self) -> bool {
        self.r.3 - self.r.0 < 12
    }

    fn timed_out(&self, secs: u64) -> bool {
        self.step_at.elapsed() > Duration::from_secs(secs)
    }

    /// One tick per drawn frame.
    pub fn tick(&mut self, app: &mut App, ctx: &egui::Context) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64() * 1e3;
        self.last_frame = now;
        if !matches!(self.step, Step::Start | Step::Done) {
            self.frames.0.push(dt);
            if self.save_started.is_some() {
                self.save_frames.0.push(dt);
            }
        }
        // steady frames while the script runs, so intervals mean something
        ctx.request_repaint();
        let info = app.video.info();
        match self.step {
            Step::Start => {
                // let the window reach its full size first (a panel remembers the size it had when it first appeared)
                self.warmup_frames += 1;
                if self.warmup_frames < 20 {
                    return;
                }
                let (codec, name) = match media_core::probe::probe_file(
                    &self.file,
                    &media_core::probe::ProbeLimits::default(),
                    None,
                ) {
                    Ok(m) => (
                        m.video.map(|v| v.codec),
                        self.file
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                    ),
                    Err(e) => {
                        self.check("open", false, format!("probe: {e}"));
                        return self.finish(app, ctx);
                    }
                };
                let clip = ClipRef {
                    path: self.file.clone(),
                    name,
                    identity: "selftest".into(),
                    codec,
                };
                self.clip = Some(clip.clone());
                app.editor.begin(ctx, clip);
                if let Some(n) = app.editor.notice.clone() {
                    self.check("open", false, n);
                    return self.finish(app, ctx);
                }
                self.go(Step::WaitOpen);
            }
            Step::WaitOpen => {
                if app.editor.is_open() && info.open && app.has_preview_frame() {
                    let ms = self.step_at.elapsed().as_secs_f64() * 1e3;
                    self.phases.push((
                        "editor_open".into(),
                        Json::obj([
                            ("scan_and_player_open_ms", Json::Num(ms)),
                            ("player_open_ms", Json::Num(info.open_ms)),
                            ("backend", Json::str(info.backend.clone())),
                            ("tracks_in_player", Json::UInt(info.tracks.len() as u64)),
                        ]),
                    ));
                    self.check("open", true, format!("{} in {ms:.0} ms", info.backend));
                    self.mem.push(MemPoint::capture("selftest_editor_open"));
                    if self.seek_env_invalid {
                        self.check(
                            "SEEK-EDITOR-R series",
                            false,
                            "MF_EDITOR_SEEKS has an entry that is not a non-negative number",
                        );
                        return self.finish(app, ctx);
                    }
                    if self.seek_targets.is_empty() {
                        self.go(Step::Edit);
                    } else {
                        self.go(Step::SeekSeries);
                    }
                } else if app.editor.notice.is_some() || (!app.editor.is_active()) {
                    let n = app
                        .editor
                        .notice
                        .clone()
                        .unwrap_or_else(|| "editor closed".into());
                    self.check("open", false, n);
                    self.finish(app, ctx);
                } else if info.error.is_some() {
                    self.check(
                        "open",
                        false,
                        format!("player: {}", info.error.unwrap_or_default()),
                    );
                    self.finish(app, ctx);
                } else if self.timed_out(60) {
                    let why = format!(
                        "timeout (60 s): editor open {}, player open {}, preview frame {}, backend {:?}, player error {:?}",
                        app.editor.is_open(),
                        info.open,
                        app.has_preview_frame(),
                        info.backend,
                        info.error
                    );
                    self.check("open", false, why);
                    self.finish(app, ctx);
                }
            }
            Step::Edit => {
                let ed = &mut app.editor;
                let (a0, b0, a1, b1) = (
                    i64::from(self.r.0),
                    i64::from(self.r.1),
                    i64::from(self.r.2),
                    i64::from(self.r.3),
                );
                let r1 = ed.script_add(Time::from_secs(a0), Time::from_secs(b0));
                let r2 = ed.script_add(Time::from_secs(a1), Time::from_secs(b1));
                let overlap = ed.script_add(Time::from_secs(b0 - 1), Time::from_secs(a1 + 1));
                self.check(
                    "EDIT-01 add",
                    r1.is_ok() && r2.is_ok() && ed.script_summary().is_some_and(|s| s.ranges == 2),
                    format!("{r1:?} {r2:?}"),
                );
                self.check(
                    "EDIT-02 overlap refused, nothing changed",
                    overlap.is_err() && ed.script_summary().is_some_and(|s| s.ranges == 2),
                    format!("{overlap:?}"),
                );
                let t0 = Instant::now();
                // the second range's start is dragged 1 s earlier in 40 events (one gesture)
                let drag = ed.script_drag_start(1, Time::from_secs(a1 - 1), 40);
                let drag_ms = t0.elapsed().as_secs_f64() * 1e3;
                let after = ed.script_summary();
                let total = (b0 - a0 + b1 - a1 + 1) * 1000;
                let before = total - 1000;
                self.check(
                    "EDIT-02 drag boundary",
                    drag.is_ok() && after.is_some_and(|s| s.total_ms == total),
                    format!("{drag:?} {after:?} ({drag_ms:.2} ms for 40 events)"),
                );
                // the whole drag is ONE undo step
                let u = ed.script_undo(false);
                let undone = ed.script_summary();
                let r = ed.script_undo(true);
                let redone = ed.script_summary();
                self.check(
                    "EDIT-03 undo/redo of a drag = one step",
                    u && r
                        && undone.is_some_and(|s| s.total_ms == before)
                        && redone.is_some_and(|s| s.total_ms == total),
                    format!("undone {undone:?}, redone {redone:?}"),
                );
                self.go(Step::Seek);
            }
            Step::Seek => {
                // a short selection is played from its start to its end; a long one from 1.5 s before the first boundary until after the second range began
                let (a0, b0, _, b1) = self.r;
                let t = if self.full_preview() {
                    f64::from(a0)
                } else {
                    f64::from(b0) - 1.5
                };
                let _ = b1;
                self.seek_target_s = t;
                self.seek_sent = Some(Instant::now());
                app.editor
                    .script_seek(Time::from_hns((t * 1e7).round() as i64), &mut |c| {
                        app.video.send(c)
                    });
                self.go(Step::WaitSeek);
            }
            Step::SeekSeries => match self.seek_targets.get(self.seek_idx).copied() {
                Some(t) => {
                    self.seek_target_s = t;
                    self.seek_sent = Some(Instant::now());
                    app.editor
                        .script_seek(Time::from_hns((t * 1e7).round() as i64), &mut |c| {
                            app.video.send(c)
                        });
                    self.go(Step::WaitSeekSeries);
                }
                None => {
                    let n = self.seek_rows.len();
                    let flag = |r: &Json, key: &str| matches!(r, Json::Obj(o) if o.iter().any(|(k, v)| k == key && matches!(v, Json::Bool(true))));
                    let refused = self.seek_rows.iter().filter(|r| flag(r, "refused")).count();
                    let timed_out = self
                        .seek_rows
                        .iter()
                        .filter(|r| flag(r, "timed_out"))
                        .count();
                    self.check(
                            "SEEK-EDITOR-R series",
                            n == self.seek_targets.len() && n > 0 && timed_out == 0,
                            format!("{n} seeks measured in the editor window, {refused} refused as not exact, {timed_out} timed out"),
                        );
                    self.phases.push((
                        "editor_seek_series".into(),
                        Json::Arr(std::mem::take(&mut self.seek_rows)),
                    ));
                    self.finish(app, ctx);
                }
            },
            Step::WaitSeekSeries => {
                // only the report of THIS seek counts: an older refusal or an old position must not end the wait
                let refused = info
                    .seek_refused_target_s
                    .is_some_and(|t| (t - self.seek_target_s).abs() < 1e-3);
                let arrived = !refused
                    && info
                        .last_seek
                        .as_ref()
                        .is_some_and(|s| (s.target_s - self.seek_target_s).abs() < 1e-3)
                    && (info.pos_s - self.seek_target_s).abs() < 0.12;
                if arrived || refused || self.timed_out(20) {
                    let ms = self
                        .seek_sent
                        .map_or(0.0, |t| t.elapsed().as_secs_f64() * 1e3);
                    self.seek_rows.push(Json::obj([
                        ("target_s", Json::Num(self.seek_target_s)),
                        ("ms_until_position_published", Json::Num(ms)),
                        ("position_s", Json::Num(info.pos_s)),
                        ("arrived", Json::Bool(arrived)),
                        ("refused", Json::Bool(refused)),
                        ("timed_out", Json::Bool(!arrived && !refused)),
                    ]));
                    self.seek_idx += 1;
                    self.go(Step::SeekSeries);
                }
            }
            Step::WaitSeek => {
                if (info.pos_s - self.seek_target_s).abs() < 0.12 {
                    let ms = self
                        .seek_sent
                        .map_or(0.0, |t| t.elapsed().as_secs_f64() * 1e3);
                    self.phases.push((
                        "exact_seek_to_first_range".into(),
                        Json::obj([("ms_until_position_published", Json::Num(ms))]),
                    ));
                    self.check("EDIT-04 seek", true, format!("{ms:.0} ms"));
                    app.video.send(VCmd::Play);
                    self.samples.clear();
                    self.go(Step::Play);
                } else if self.timed_out(10) {
                    self.check(
                        "EDIT-04 seek",
                        false,
                        format!("position {:.3} s after 10 s", info.pos_s),
                    );
                    self.finish(app, ctx);
                }
            }
            Step::Play => {
                self.samples
                    .push((self.step_at.elapsed().as_secs_f64(), info.pos_s));
                let began = self.step_at.elapsed() > Duration::from_millis(400);
                let (_, b0, a1, b1) = self.r;
                let full = self.full_preview();
                let reached = !full && info.pos_s >= f64::from(a1) - 1.0 + 1.5;
                if (began && !info.playing) || reached || self.timed_out(25) {
                    // the rejected part between the ranges is [b0, a1-1): after the start nothing may dwell in it
                    let (g0, g1) = (f64::from(b0) + 0.25, f64::from(a1) - 1.0 - 0.25);
                    let in_gap = self
                        .samples
                        .iter()
                        .filter(|(_, p)| *p > g0 && *p < g1)
                        .count();
                    let last = self.samples.last().map_or(0.0, |s| s.1);
                    let el = self.step_at.elapsed().as_secs_f64();
                    self.phases.push((
                        "preview_joined".into(),
                        Json::obj([
                            ("seconds", Json::Num(el)),
                            ("jumps", Json::UInt(info.plan_jumps)),
                            ("samples_in_rejected_gap", Json::UInt(in_gap as u64)),
                            ("final_position_s", Json::Num(last)),
                            ("a_v_skew_p95_ms", Json::Num(info.av_skew_p95_ms)),
                            ("dropped_late", Json::UInt(info.dropped_late)),
                        ]),
                    ));
                    self.check(
                        "EDIT-05 preview skips the rejected part",
                        info.plan_jumps == 1 && in_gap == 0,
                        format!("jumps {} samples in gap {in_gap}", info.plan_jumps),
                    );
                    if full {
                        let want = f64::from(b1);
                        self.check(
                            "EDIT-05 preview ends after the last range",
                            !info.playing && (last - want).abs() < 0.4 && (4.0..8.0).contains(&el),
                            format!("final {last:.2} s after {el:.1} s"),
                        );
                    } else {
                        self.check(
                            "EDIT-05 preview continues in the next range",
                            last >= f64::from(a1) - 1.0,
                            format!("position {last:.2} s after {el:.1} s"),
                        );
                    }
                    self.mem.push(MemPoint::capture("selftest_after_preview"));
                    app.video.send(VCmd::Pause);
                    self.go(Step::Shot);
                }
            }
            Step::Shot if !self.shot => self.go(Step::SaveJoined),
            Step::Shot => {
                // a picture of THIS window (synthetic clip) with the ranges on the timeline, for the visual check of the layout
                match self.shot_done.clone() {
                    None => {
                        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                        let flag = std::sync::Arc::clone(&done);
                        let path = self
                            .out
                            .clone()
                            .unwrap_or_else(|| PathBuf::from("editor-selftest.json"))
                            .with_extension("png");
                        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                            egui::ScreenshotCallback::new(move |img| {
                                let [w, h] = img.size;
                                if let Err(e) =
                                    crate::png_out::write(&path, w as u32, h as u32, img.as_raw())
                                {
                                    eprintln!("editor-selftest: cannot write the screenshot: {e}");
                                }
                                flag.store(true, std::sync::atomic::Ordering::Release);
                            }),
                        ));
                        self.shot_done = Some(done);
                    }
                    Some(d) => {
                        if d.load(std::sync::atomic::Ordering::Acquire) || self.timed_out(8) {
                            self.go(Step::SaveJoined);
                        }
                    }
                }
            }
            Step::SaveJoined => {
                self.save_started = Some(Instant::now());
                self.save_frames = Frames::default();
                match app
                    .editor
                    .script_save(ctx, SaveMode::Joined, SnapPolicy::Cover)
                {
                    Ok(t) => {
                        self.check("EDIT-07 plan exact", true, t);
                        self.go(Step::WaitJoined);
                    }
                    Err(e) => {
                        self.check("EDIT-07 plan", false, e);
                        self.finish(app, ctx);
                    }
                }
            }
            Step::WaitJoined | Step::WaitSeparate | Step::WaitExact => {
                if !app.editor.script_saving()
                    && let Some((ok, lines)) = app.editor.script_result()
                {
                    let ms = self
                        .save_started
                        .take()
                        .map_or(0.0, |t| t.elapsed().as_secs_f64() * 1e3);
                    let name = match self.step {
                        Step::WaitJoined => "save_joined",
                        Step::WaitExact => "save_exact",
                        _ => "save_separate",
                    };
                    self.phases.push((
                        name.into(),
                        Json::obj([
                            ("ms", Json::Num(ms)),
                            ("ok", Json::Bool(ok)),
                            ("ui_frames_during_save", self.save_frames.json()),
                            (
                                "report",
                                Json::Arr(lines.iter().map(|l| Json::str(l.clone())).collect()),
                            ),
                        ]),
                    ));
                    self.check(
                        match self.step {
                            Step::WaitJoined => "EDIT-07 save joined (window)",
                            Step::WaitExact => "EDIT-15 exact save joined (window)",
                            _ => "EDIT-08 save separate (window)",
                        },
                        ok,
                        lines.first().cloned().unwrap_or_default(),
                    );
                    self.mem
                        .push(MemPoint::capture(if self.step == Step::WaitJoined {
                            "selftest_after_save_joined"
                        } else {
                            "selftest_after_save_separate"
                        }));
                    app.editor.script_clear_result();
                    self.go(match self.step {
                        Step::WaitJoined => Step::SaveSeparate,
                        Step::WaitSeparate => Step::SaveExact,
                        _ => Step::Close,
                    });
                } else if self.timed_out(120) {
                    self.check("save", false, "timeout (120 s)");
                    self.finish(app, ctx);
                }
            }
            Step::SaveSeparate => {
                self.save_started = Some(Instant::now());
                self.save_frames = Frames::default();
                match app
                    .editor
                    .script_save(ctx, SaveMode::Separate, SnapPolicy::Cover)
                {
                    Ok(_) => self.go(Step::WaitSeparate),
                    Err(e) => {
                        self.check("EDIT-08 plan", false, e);
                        self.finish(app, ctx);
                    }
                }
            }
            Step::SaveExact => {
                // only H.264 can be saved exactly (HEVC is refused by the planner: recorded as not applicable, never as a pass)
                let h264 = self
                    .clip
                    .as_ref()
                    .is_some_and(|c| c.codec.as_deref() == Some("h264"));
                if !h264 {
                    self.phases.push((
                        "save_exact".into(),
                        Json::obj([("status", Json::str("N/A: source is not H.264"))]),
                    ));
                    self.go(Step::Close);
                } else {
                    self.save_started = Some(Instant::now());
                    self.save_frames = Frames::default();
                    match app.editor.script_save_exact(ctx, SaveMode::Joined) {
                        Ok(t) => {
                            self.check("EDIT-15 exact plan", true, t);
                            self.go(Step::WaitExact);
                        }
                        Err(e) => {
                            self.check("EDIT-15 exact plan", false, e);
                            self.finish(app, ctx);
                        }
                    }
                }
            }
            Step::Close => {
                if !self.closed_once {
                    self.closed_once = true;
                    let closed = app.editor.close();
                    app.video.send(VCmd::Close);
                    self.check("EDIT-14 editor closes without a running save", closed, "");
                }
                if self.step_at.elapsed() > Duration::from_millis(300) || !app.video.info().open {
                    if self.cycles > 0 {
                        self.go(Step::CycleStart);
                    } else {
                        self.finish(app, ctx);
                    }
                }
            }
            // lifecycle: open and close the editor (scan thread, player thread, FFmpeg or Media Foundation) several more times
            Step::CycleStart => {
                let Some(clip) = self.clip.clone() else {
                    self.check("EDIT-14 lifecycle", false, "no clip");
                    return self.finish(app, ctx);
                };
                app.editor.begin(ctx, clip);
                self.go(Step::CycleWait);
            }
            Step::CycleWait => {
                if app.editor.is_open() && info.open {
                    let _ = app
                        .editor
                        .script_add(Time::from_secs(1), Time::from_secs(3));
                    app.editor
                        .script_seek(Time::from_secs(1), &mut |c| app.video.send(c));
                    let _ = app.editor.close();
                    app.video.send(VCmd::Close);
                    self.go(Step::CycleSettle);
                } else if self.timed_out(30)
                    || (!app.editor.is_active() && app.editor.notice.is_some())
                {
                    self.check(
                        "EDIT-14 lifecycle",
                        false,
                        format!(
                            "cycle {} did not open: {:?}",
                            self.cycle + 1,
                            app.editor.notice
                        ),
                    );
                    self.finish(app, ctx);
                }
            }
            Step::CycleSettle => {
                if self.step_at.elapsed() > Duration::from_millis(500) && !info.open {
                    self.mem.push(MemPoint::capture("cycle_closed"));
                    self.cycle += 1;
                    if self.cycle < self.cycles {
                        self.go(Step::CycleStart);
                    } else {
                        self.judge_cycles();
                        self.finish(app, ctx);
                    }
                } else if self.timed_out(20) {
                    self.check(
                        "EDIT-14 lifecycle",
                        false,
                        "the player did not close in 20 s",
                    );
                    self.finish(app, ctx);
                }
            }
            Step::Done => {}
        }
    }

    /// Criteria written BEFORE the first measurement: over the cycles after the first (the first one warms caches and loads the libraries) the open
    /// handles may grow by at most 5 per cycle on average, and the private memory by at most 20 MiB in total.
    fn judge_cycles(&mut self) {
        let pts: Vec<(u64, f64)> = self
            .mem
            .iter()
            .filter(|m| m.label() == "cycle_closed")
            .map(|m| (m.handles(), m.private_mib()))
            .collect();
        if pts.len() < 3 {
            self.check(
                "EDIT-14 lifecycle",
                false,
                format!("only {} cycles measured", pts.len()),
            );
            return;
        }
        let n = pts.len();
        let dh = (pts[n - 1].0 as f64 - pts[1].0 as f64) / (n as f64 - 2.0);
        let dp = pts[n - 1].1 - pts[0].1;
        let detail = format!(
            "{n} cycles; handles per cycle {dh:+.1} (limit 5; first {} last {}); private memory {dp:+.1} MiB (limit 20; first {:.1} last {:.1})",
            pts[0].0,
            pts[n - 1].0,
            pts[0].1,
            pts[n - 1].1
        );
        self.check("EDIT-14 lifecycle", dh <= 5.0 && dp <= 20.0, detail);
    }

    fn finish(&mut self, app: &mut App, ctx: &egui::Context) {
        if self.step == Step::Done {
            return;
        }
        let _ = app.editor.close();
        self.mem.push(MemPoint::capture("selftest_end"));
        let ok = self.checks.iter().all(|c| c.1) && !self.checks.is_empty();
        let doc = Json::obj([
            ("file", Json::str(self.file.to_string_lossy().into_owned())),
            ("overall", Json::str(if ok { "PASS" } else { "FAIL" })),
            ("elapsed_s", Json::Num(self.began.elapsed().as_secs_f64())),
            (
                "checks",
                Json::Arr(
                    self.checks
                        .iter()
                        .map(|(id, ok, d)| {
                            Json::obj([
                                ("id", Json::str(id.clone())),
                                ("status", Json::str(if *ok { "PASS" } else { "FAIL" })),
                                ("detail", Json::str(d.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("phases", Json::Obj(self.phases.clone())),
            ("ui_frame_intervals_all_phases", self.frames.json()),
            (
                "memory_inventory",
                Json::Arr(self.mem.iter().map(MemPoint::to_json).collect()),
            ),
        ]);
        let text = doc.pretty();
        match &self.out {
            Some(p) => {
                if let Some(d) = p.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                if let Err(e) = std::fs::write(p, text.as_bytes()) {
                    eprintln!("cannot write {}: {e}", p.display());
                }
            }
            None => println!("{text}"),
        }
        self.go(Step::Done);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
