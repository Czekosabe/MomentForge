//! Scripted check of edit recovery in the real window (`mf-library --recovery-selftest make|check|discard ...`, Task 017-U, EDT-PROJECT-01).
//!
//! It drives the SAME methods the interactive controls use (add a range, change a track, drag a boundary, the recovery list, "Wznów", "Odrzuć"); the
//! file system actions between the runs (killing the process, modifying the source, renaming a folder) are done by the scenario script, which also
//! verifies the original recording independently.
//!
//! * `make`: opens the clip (a SYNTHETIC clip of an isolated library), selects two ranges, changes two tracks, makes a quick series of changes, waits
//!   until autosave has stored exactly what the document holds, writes the expectation file and then ends the process cleanly or - with
//!   `--recovery-crash` - by `abort()` (the own process dies without any cleanup);
//! * `check`: finds the stored edit in the recovery list, records the state of its source, and when the source is available resumes it in the editor
//!   and compares ranges and track settings with the expectation file;
//! * `discard`: discards the stored edit through the same path as the "Odrzuć" button, then tries a delayed write issued before the discard.
//!
//! Every result is a line in the JSON written to `--out`; a step that does not reach its goal in time records a FAIL with the reason.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use edit_core::time::Time;
use eframe::egui;
use library::projects::{ProjectStore, next_seq};
use mf_harness::json::Json;

use crate::app::App;
use crate::editor_ui::ClipRef;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Warmup,
    WaitClip,
    WaitOpen,
    WaitStored,
    WaitBurst,
    WaitRecovery,
    WaitResumed,
    Done,
}

/// The script's state.
pub struct RecoveryScript {
    phase: String,
    file: PathBuf,
    out: Option<PathBuf>,
    expect_file: Option<PathBuf>,
    expect_state: Option<String>,
    crash: Option<String>,
    step: Step,
    step_at: Instant,
    frames: u32,
    clip: Option<ClipRef>,
    checks: Vec<(String, bool, String)>,
    facts: Vec<(String, Json)>,
    edit_at: Option<Instant>,
    hash_before: u64,
}

fn fnv(path: &Path) -> u64 {
    std::fs::read(path)
        .unwrap_or_default()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, x| {
            (h ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// The lines of a project text that describe the edit itself (ranges and tracks), not the view.
fn edit_lines(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| l.starts_with("range ") || l.starts_with("track "))
        .map(String::from)
        .collect()
}

impl RecoveryScript {
    /// `phase`: `make`, `check` or `discard`.
    #[must_use]
    pub fn new(
        phase: &str,
        file: PathBuf,
        out: Option<PathBuf>,
        expect_file: Option<PathBuf>,
        expect_state: Option<String>,
        crash: Option<String>,
    ) -> Self {
        let hash_before = fnv(&file);
        Self {
            phase: phase.to_string(),
            file,
            out,
            expect_file,
            expect_state,
            crash,
            step: Step::Warmup,
            step_at: Instant::now(),
            frames: 0,
            clip: None,
            checks: Vec::new(),
            facts: Vec::new(),
            edit_at: None,
            hash_before,
        }
    }

    fn check(&mut self, id: &str, ok: bool, detail: impl Into<String>) {
        self.checks.push((id.into(), ok, detail.into()));
    }

    fn go(&mut self, s: Step) {
        self.step = s;
        self.step_at = Instant::now();
    }

    fn lookup(&self, app: &App) -> Option<ClipRef> {
        let store = ProjectStore::open(app.db_path()).ok()?;
        let c = store
            .clip_at_path(&self.file.to_string_lossy())
            .ok()
            .flatten()?;
        (!c.identity.is_empty()).then(|| ClipRef {
            path: PathBuf::from(&c.path),
            name: c.name,
            identity: c.identity,
            codec: c.codec,
        })
    }

    fn stored(&self, app: &App) -> Option<String> {
        let id = &self.clip.as_ref()?.identity;
        ProjectStore::open(app.db_path())
            .ok()?
            .load(id)
            .ok()
            .flatten()
            .map(|p| p.payload)
    }

    /// One frame of the script.
    pub fn tick(&mut self, app: &mut App, ctx: &egui::Context) {
        ctx.request_repaint_after(Duration::from_millis(40));
        let timeout = |s: &Self, secs: u64| s.step_at.elapsed() > Duration::from_secs(secs);
        match self.step {
            Step::Warmup => {
                self.frames += 1;
                if self.frames > 20 {
                    self.go(if self.phase == "make" {
                        Step::WaitClip
                    } else {
                        Step::WaitRecovery
                    });
                }
            }
            Step::WaitClip => {
                if let Some(c) = self.lookup(app) {
                    self.clip = Some(c.clone());
                    app.editor.begin(ctx, c);
                    self.go(Step::WaitOpen);
                } else if timeout(self, 30) {
                    self.check(
                        "clip-known-to-library",
                        false,
                        "the library did not index the clip in 30 s",
                    );
                    self.finish(app, ctx);
                }
            }
            Step::WaitOpen => {
                if app.editor.is_open() && app.video.info().open {
                    let r = |a: f64, b: f64| {
                        (
                            Time::new((a * 1000.0) as i128, 1000).expect("valid time"),
                            Time::new((b * 1000.0) as i128, 1000).expect("valid time"),
                        )
                    };
                    let ((a1, b1), (a2, b2)) = (r(0.5, 1.5), r(2.0, 3.0));
                    let ok = app.editor.script_add(a1, b1).is_ok()
                        && app.editor.script_add(a2, b2).is_ok();
                    let t = app.editor.script_track(0, Some(0.5), None, None).is_ok()
                        && app
                            .editor
                            .script_track(1, None, Some(true), Some(false))
                            .is_ok();
                    self.check(
                        "edit-made",
                        ok && t,
                        "two ranges, track 0 gain 0.5, track 1 muted and excluded from the output",
                    );
                    self.edit_at = Some(Instant::now());
                    self.go(Step::WaitStored);
                } else if timeout(self, 40) {
                    self.check("editor-open", false, "the editor did not open in 40 s");
                    self.finish(app, ctx);
                }
            }
            Step::WaitStored => {
                let want = app.editor.script_project_text().map(|t| edit_lines(&t));
                let have = self.stored(app).map(|t| edit_lines(&t));
                if want.is_some() && want == have {
                    let ms = self.edit_at.map_or(0, |t| t.elapsed().as_millis());
                    self.facts
                        .push(("autosave_first_store_ms".into(), Json::UInt(ms as u64)));
                    self.check(
                        "autosave-stored-exact-edit",
                        ms <= 5_000,
                        format!("stored {ms} ms after the change (limit 5000)"),
                    );
                    if self.crash.as_deref() == Some("early")
                        && let (Some(t), Some(p)) =
                            (app.editor.script_project_text(), &self.expect_file)
                    {
                        let _ = std::fs::write(p, t); // the state the database must still hold after the crash
                    }
                    // a quick series of changes: one gesture drag with many steps, then more drags; the writes must be merged
                    let w0 = app.editor.script_autosave_writes();
                    for i in 0..40u32 {
                        let t = Time::new(500 + i128::from(i) * 10, 1000).expect("valid time");
                        let _ = app.editor.script_drag_start(0, t, 1);
                    }
                    self.facts.push(("burst_changes".into(), Json::UInt(40)));
                    self.facts
                        .push(("writes_before_burst".into(), Json::UInt(w0)));
                    self.edit_at = Some(Instant::now());
                    if self.crash.as_deref() == Some("early") {
                        // the process dies with the burst still waiting in the writer: the last complete stored state must survive
                        self.finish(app, ctx);
                    } else {
                        self.go(Step::WaitBurst);
                    }
                } else if timeout(self, 12) {
                    self.check(
                        "autosave-stored-exact-edit",
                        false,
                        "the stored edit never matched the document within 12 s",
                    );
                    self.finish(app, ctx);
                }
            }
            Step::WaitBurst => {
                let want = app.editor.script_project_text().map(|t| edit_lines(&t));
                let have = self.stored(app).map(|t| edit_lines(&t));
                if want.is_some() && want == have {
                    let w1 = app.editor.script_autosave_writes();
                    let w0 = self
                        .facts
                        .iter()
                        .find(|f| f.0 == "writes_before_burst")
                        .and_then(|f| {
                            if let Json::UInt(v) = f.1 {
                                Some(v)
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    self.facts
                        .push(("writes_for_burst".into(), Json::UInt(w1 - w0)));
                    self.check(
                        "burst-merged",
                        w1 - w0 <= 4,
                        format!("40 quick changes produced {} writes", w1 - w0),
                    );
                    self.check(
                        "burst-stored-exact-edit",
                        true,
                        "stored edit equals the document after the series",
                    );
                    if let Some(t) = app.editor.script_project_text()
                        && let Some(p) = &self.expect_file
                    {
                        let _ = std::fs::write(p, t);
                    }
                    self.finish(app, ctx);
                } else if timeout(self, 12) {
                    self.check(
                        "burst-stored-exact-edit",
                        false,
                        "the stored edit did not catch up within 12 s",
                    );
                    self.finish(app, ctx);
                }
            }
            Step::WaitRecovery => {
                if !app.scan_idle() && !timeout(self, 60) {
                    return; // judge the source only after the startup scan has brought the index up to date
                }
                let db = app.db_path().to_path_buf();
                app.editor.recovery.refresh(&db);
                let clip = self.lookup(app);
                let entry = app
                    .editor
                    .recovery
                    .visible()
                    .into_iter()
                    .find(|e| {
                        clip.as_ref().is_none_or(|c| e.info.identity == c.identity)
                            || e.info
                                .last_path
                                .eq_ignore_ascii_case(&self.file.to_string_lossy())
                    })
                    .cloned();
                if let Some(e) = entry {
                    let state = format!("{:?}", e.state);
                    self.facts.push(("state".into(), Json::str(state.clone())));
                    self.facts.push((
                        "stored_ranges".into(),
                        Json::UInt(u64::from(e.info.range_count)),
                    ));
                    let want = self
                        .expect_state
                        .clone()
                        .unwrap_or_else(|| "Available".into());
                    self.check("recovery-found", true, format!("source state: {state}"));
                    self.check(
                        "source-state-as-expected",
                        state.starts_with(&want),
                        format!("expected {want}, got {state}"),
                    );
                    if self.phase == "discard" {
                        self.discard(app, &e.info.identity, &e.info.last_path);
                        return self.finish(app, ctx);
                    }
                    if state == "Available"
                        && let Some(c) = e.clip.clone()
                    {
                        let clip = ClipRef {
                            path: PathBuf::from(&c.path),
                            name: c.name,
                            identity: e.info.identity.clone(),
                            codec: c.codec,
                        };
                        self.clip = Some(clip.clone());
                        app.editor.recovery.auto_resume = Some(e.info.identity);
                        app.editor.begin(ctx, clip);
                        self.go(Step::WaitResumed);
                    } else {
                        // not resumable: the stored edit must still be there afterwards
                        self.check(
                            "stored-edit-kept",
                            e.info.range_count > 0,
                            "the entry stays in the list and in the database",
                        );
                        self.finish(app, ctx);
                    }
                } else if timeout(self, 15) {
                    self.check(
                        "recovery-found",
                        self.expect_state.as_deref() == Some("None"),
                        "no stored edit found within 15 s",
                    );
                    self.finish(app, ctx);
                }
            }
            Step::WaitResumed => {
                if app.editor.is_open() && app.video.info().open {
                    let got = app.editor.script_project_text().map(|t| edit_lines(&t));
                    let want = self
                        .expect_file
                        .as_ref()
                        .and_then(|p| std::fs::read_to_string(p).ok())
                        .map(|t| edit_lines(&t));
                    self.check(
                        "resumed-edit-equals-stored",
                        got.is_some() && got == want,
                        format!(
                            "restored {} lines, expected {} lines",
                            got.as_ref().map_or(0, Vec::len),
                            want.as_ref().map_or(0, Vec::len)
                        ),
                    );
                    self.check(
                        "resume-is-one-undo-step",
                        app.editor.script_undo(false)
                            && app.editor.script_summary().is_some_and(|s| s.ranges == 0),
                        "one undo returns to the empty edit",
                    );
                    app.editor.script_undo(true);
                    self.finish(app, ctx);
                } else if timeout(self, 40) {
                    self.check(
                        "resumed-edit-equals-stored",
                        false,
                        "the editor did not open in 40 s",
                    );
                    self.finish(app, ctx);
                }
            }
            Step::Done => {}
        }
    }

    fn discard(&mut self, app: &mut App, identity: &str, path: &str) {
        let store = ProjectStore::open(app.db_path()).ok();
        let older = next_seq(); // a write that was issued before the discard and is delivered after it
        app.editor.script_discard_stored(identity, Path::new(path));
        let gone = wait_until(Duration::from_secs(5), || {
            store
                .as_ref()
                .is_some_and(|s| s.load(identity).ok().flatten().is_none())
        });
        self.check(
            "discard-removes-stored-edit",
            gone,
            "the stored edit is gone after the discard",
        );
        let late = store
            .as_ref()
            .map(|s| s.write(identity, Path::new(path), 1, "late", 1, older));
        self.check(
            "late-write-refused",
            matches!(late, Some(Ok(library::projects::WriteOutcome::Stale))),
            format!("{late:?}"),
        );
        self.check(
            "not-in-recovery-list",
            {
                let db = app.db_path().to_path_buf();
                app.editor.recovery.refresh(&db);
                app.editor
                    .recovery
                    .visible()
                    .iter()
                    .all(|e| e.info.identity != identity)
            },
            "the discarded edit is not offered again",
        );
    }

    fn finish(&mut self, app: &mut App, ctx: &egui::Context) {
        if self.step == Step::Done {
            return;
        }
        self.go(Step::Done);
        let hash_after = fnv(&self.file);
        self.check(
            "original-untouched",
            hash_after == self.hash_before,
            format!(
                "hash before {:016x}, after {:016x}",
                self.hash_before, hash_after
            ),
        );
        let ok = self.checks.iter().all(|c| c.1) && !self.checks.is_empty();
        let doc = Json::obj([
            ("phase", Json::str(self.phase.clone())),
            ("overall", Json::str(if ok { "PASS" } else { "FAIL" })),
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
            ("facts", Json::Obj(self.facts.clone())),
        ]);
        if let Some(o) = &self.out {
            let _ = std::fs::write(o, doc.pretty());
        }
        if self.phase == "make" && self.crash.is_some() {
            // the own process dies here without any cleanup (no flush, no Drop)
            std::process::abort();
        }
        let _ = app.editor.close();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

fn wait_until(timeout: Duration, mut f: impl FnMut() -> bool) -> bool {
    let t = Instant::now();
    while t.elapsed() < timeout {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    false
}
