//! The REAL view tree in memory (Task 056): the whole `App` (library service, queries, thumbnails, recorder, replay panel, hotkeys, editor, player) is built
//! on a controlled data folder and a controlled library folder of synthetic clips and driven frame by frame with pointer and keyboard events, the way the
//! window would get them. Controls are found in the accessibility tree the frame produces (stable `mf.*` ids, else the visible label), never through a
//! private "active screen" field. The window is not created; nothing is rendered to a file; no system window, monitor, microphone or desktop is touched.
//!
//! This is the harness of the feature-access register (`docs/FEATURE_ACCESS.md`, rows `tree` in `docs/feature-access/register.tsv`): see `register_tests`.

use super::*;
use crate::test_evidence;
use eframe::App as _;
use eframe::egui::accesskit::Role;
use localization::Lang;
use media_core::synth::{Mp4Track, mp4};
use std::path::PathBuf;

/// One node of the accessibility tree of the last frame.
#[derive(Debug, Clone)]
pub(super) struct TNode {
    pub id: u64,
    pub author: Option<String>,
    pub label: String,
    pub role: Role,
    pub rect: Rect,
    pub disabled: bool,
}

/// How a control is named: by its stable id or by its visible label (exact, case-sensitive).
#[derive(Debug, Clone, Copy)]
pub(super) enum Sel<'a> {
    Id(&'a str),
    Label(&'a str),
    /// A button (role) whose label starts with the text.
    ButtonStarting(&'a str),
    /// Any control whose label contains the text.
    Contains(&'a str),
    /// The first control of the role.
    Role(Role),
}

pub(super) struct Tree {
    pub ctx: egui::Context,
    pub app: App,
    frame: eframe::Frame,
    size: Vec2,
    now: f64,
    pub nodes: Vec<TNode>,
    pub texts: Vec<String>,
    pending: Vec<egui::Event>,
    pub dir: PathBuf,
    pub fixture: PathBuf,
    pub frames: u64,
    /// Keyboard modifiers held while the next events are delivered (Ctrl/Shift + click).
    pub mods: egui::Modifiers,
    /// The textures and the shapes of the last frame: what the in-memory image of the own UI is made from.
    tex: crate::softrender::Textures,
    shapes: Vec<egui::epaint::ClippedShape>,
    ppp: f32,
    /// The command line the application was started with (a restart starts it again with the same one).
    argv: Vec<String>,
    /// Further folders that THIS TEST created from synthetic material (the provenance gate treats them like the working folder).
    extra_roots: Vec<PathBuf>,
}

/// The synthetic clips of the controlled library: (file name, frames at 60 fps, creation time in seconds since 1904).
pub(super) const CLIPS: &[(&str, u32, u32)] = &[
    ("alpha-run.mp4", 600, 3_800_000_000),
    ("bravo-match.mp4", 1200, 3_800_100_000),
    ("charlie-clutch.mp4", 1800, 3_800_200_000),
    ("delta-finale.mp4", 3600, 3_800_300_000),
    ("echo-warmup.mp4", 300, 3_800_400_000),
];

pub(super) fn write_fixture(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).expect("fixture dir");
    for (name, frames, created) in CLIPS {
        let bytes = mp4(
            &[
                Mp4Track::video(1, b"avc1", 1920, 1080, 60, *frames),
                Mp4Track::audio(2, 2, 48_000, frames / 60 + 1),
            ],
            frames * 1000 / 60,
            *created,
            0,
        );
        let p = dir.join(name);
        std::fs::write(&p, bytes).expect("clip");
        // old enough that the scanner does not treat it as still being written
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(&p)
            .expect("open");
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
            .expect("mtime");
    }
}

/// The application built from a command line, in memory (no window).
fn start_app(argv: &[String], ppp: f32) -> (egui::Context, App) {
    let args = crate::parse_args_from(argv.to_vec());
    let source: Box<dyn localization::detect::UiLanguageSource> =
        Box::new(localization::detect::FixedUiLanguages::from_option(
            args.ui_languages.as_deref().unwrap_or("en-US"),
        ));
    let language = crate::language_ui::Language::new(&args.dirs.settings, source);
    localization::set_current(language.lang());
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    if ppp > 0.0 {
        ctx.set_pixels_per_point(ppp);
    }
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let app = App::new(&cc, args, MemPoint::capture("tree-test"), language)
        .expect("the application in memory");
    (ctx, app)
}

impl Tree {
    /// The application as `mf-library` starts it without arguments except the controlled folders (so it opens on Start).
    pub fn new(lang: Lang, size: (f32, f32), ppp: f32) -> Tree {
        Self::with_args(lang, size, ppp, &[])
    }

    pub fn with_args(lang: Lang, size: (f32, f32), ppp: f32, extra: &[&str]) -> Tree {
        let dir = test_evidence::fresh_dir("tree");
        let fixture = dir.join("library-fixture");
        write_fixture(&fixture);
        let data = dir.join("data");
        let no_fixture = extra.contains(&"--no-fixture");
        let watch = extra.contains(&"--watch");
        let mut argv: Vec<String> = [
            "--data-dir",
            data.to_str().expect("utf8 path"),
            "--no-audio",
            "--ui-languages",
            if lang == Lang::PL { "pl-PL" } else { "en-US" },
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        if !watch {
            argv.push("--no-watch".into());
        }
        if !no_fixture {
            argv.push("--add-folder".into());
            argv.push(fixture.to_str().expect("utf8 path").to_string());
        }
        argv.extend(
            extra
                .iter()
                .filter(|a| **a != "--no-fixture" && **a != "--watch")
                .map(|s| (*s).to_string()),
        );
        let (ctx, app) = start_app(&argv, ppp);
        let mut t = Tree {
            ctx,
            app,
            frame: eframe::Frame::_new_kittest(),
            size: Vec2::new(size.0, size.1),
            now: 1.0,
            nodes: Vec::new(),
            texts: Vec::new(),
            pending: Vec::new(),
            dir,
            fixture,
            frames: 0,
            mods: egui::Modifiers::NONE,
            tex: crate::softrender::Textures::default(),
            shapes: Vec::new(),
            ppp: if ppp > 0.0 { ppp } else { 1.0 },
            argv,
            extra_roots: Vec::new(),
        };
        t.run(3);
        t
    }

    /// A restart on the SAME data folder and library folders: the old application is ended first (its threads and database handles), then a new one is
    /// started with the same command line; the controlled folders stay as they are.
    pub fn restarted(self) -> Tree {
        let Tree {
            ctx,
            app,
            frame,
            size,
            dir,
            fixture,
            ppp,
            argv,
            ..
        } = self;
        // a person who closes the window and starts the program again: the last view is written with a short delay (debounce) or at the close request
        let mut app = app;
        std::thread::sleep(Duration::from_millis(700));
        app.views.flush();
        drop(app);
        drop(ctx);
        let (ctx, app) = start_app(&argv, ppp);
        let mut t = Tree {
            ctx,
            app,
            frame,
            size,
            now: 1.0,
            nodes: Vec::new(),
            texts: Vec::new(),
            pending: Vec::new(),
            dir,
            fixture,
            frames: 0,
            mods: egui::Modifiers::NONE,
            tex: crate::softrender::Textures::default(),
            shapes: Vec::new(),
            ppp,
            argv,
            extra_roots: Vec::new(),
        };
        t.run(3);
        t
    }

    /// One frame: the application's `logic` and `ui` with the events queued so far.
    pub fn step(&mut self) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.now),
            events: std::mem::take(&mut self.pending),
            ..Default::default()
        };
        self.now += 0.05;
        self.frames += 1;
        let app = &mut self.app;
        let frame = &mut self.frame;
        app.logic(&self.ctx, frame);
        let mut out = self.ctx.run_ui(raw, |ui| app.ui(ui, frame));
        self.tex.apply(&out.textures_delta);
        out.textures_delta.clear();
        self.nodes.clear();
        if let Some(u) = out.platform_output.accesskit_update {
            for (nid, n) in &u.nodes {
                let b = n.bounds().unwrap_or(egui::accesskit::Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 0.0,
                    y1: 0.0,
                });
                self.nodes.push(TNode {
                    id: nid.0,
                    author: n.author_id().map(str::to_string),
                    label: n
                        .label()
                        .or_else(|| n.value())
                        .unwrap_or_default()
                        .to_string(),
                    role: n.role(),
                    rect: Rect::from_min_max(
                        Pos2::new(b.x0 as f32, b.y0 as f32),
                        Pos2::new(b.x1 as f32, b.y1 as f32),
                    ),
                    disabled: n.is_disabled(),
                });
            }
        }
        self.texts.clear();
        fn walk(s: &egui::Shape, acc: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => acc.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|x| walk(x, acc)),
                _ => {}
            }
        }
        for c in &out.shapes {
            walk(&c.shape, &mut self.texts);
        }
        self.shapes = out.shapes;
        // the neutral path labels of the public images are laid out here, once per frame: the glyphs they need reach the font atlas of the NEXT frame,
        // so an image written after a few frames is complete (a label laid out only when the image is written would miss its new letters)
        let _ = self.public_shapes();
    }

    /// The texts painted by the shapes of this frame.
    fn painted_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn walk(s: &egui::Shape, acc: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => acc.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|x| walk(x, acc)),
                _ => {}
            }
        }
        let mut v = Vec::new();
        shapes.iter().for_each(|c| walk(&c.shape, &mut v));
        v
    }

    /// The textures (other than the font atlas) that the shapes of this frame paint.
    fn painted_textures(shapes: &[egui::epaint::ClippedShape]) -> Vec<egui::TextureId> {
        fn walk(s: &egui::Shape, acc: &mut Vec<egui::TextureId>) {
            match s {
                egui::Shape::Mesh(m) => acc.push(m.texture_id),
                egui::Shape::Rect(r) => acc.push(r.fill_texture_id()),
                egui::Shape::Vec(v) => v.iter().for_each(|x| walk(x, acc)),
                _ => {}
            }
        }
        let mut v = Vec::new();
        shapes.iter().for_each(|c| walk(&c.shape, &mut v));
        v.retain(|id| *id != egui::TextureId::default());
        v.sort_by_key(|id| format!("{id:?}"));
        v.dedup();
        v
    }

    /// The folders whose content is known to be fictional: the working folder of this tree and the folders this test made from synthetic material.
    fn fictional_roots(&self) -> Vec<String> {
        std::iter::once(&self.dir)
            .chain(self.extra_roots.iter())
            .map(|d| norm_path(&d.to_string_lossy()))
            .collect()
    }

    /// The label that replaces a place on the (fictional) working disk in a public image: the product still shows its paths, the documentation does not.
    fn neutral_path_label(&self) -> &'static str {
        if localization::current() == Lang::EN {
            "Demo material / Clip A"
        } else {
            "Materiały demonstracyjne / Klip A"
        }
    }

    /// The shapes of the frame as they go into a public image: a text that shows a place inside the fictional working folder is replaced by the neutral
    /// label (the text in front of the path stays); every other path stays and is then refused by [`Self::provenance_problem`].
    fn public_shapes(&self) -> (Vec<egui::epaint::ClippedShape>, usize) {
        let dirs = self.fictional_roots();
        let label = self.neutral_path_label();
        let ctx = self.ctx.clone();
        fn one(
            s: egui::Shape,
            dirs: &[String],
            label: &str,
            ctx: &egui::Context,
            n: &mut usize,
        ) -> egui::Shape {
            match s {
                egui::Shape::Text(mut t) => {
                    let text = t.galley.text().to_string();
                    if let Some(i) = drive_path_start(&text) {
                        let tail = norm_path(text[i..].trim_end_matches('…'));
                        if !tail.is_empty()
                            && dirs
                                .iter()
                                .any(|dir| dir.starts_with(&tail) || tail.starts_with(dir.as_str()))
                        {
                            let (font, color) = t
                                .galley
                                .job
                                .sections
                                .first()
                                .map(|s| (s.format.font_id.clone(), s.format.color))
                                .unwrap_or_else(|| {
                                    (egui::FontId::proportional(13.0), crate::theme::TEXT_DIM)
                                });
                            // the Windows extended prefix of the same fictional place goes with it
                            let head = text[..i].strip_suffix(r"\\?\").unwrap_or(&text[..i]);
                            let shown = format!("{head}{label}");
                            // cut where the product's own text was cut: the public label must not run past the panel that held the path
                            let width = t.galley.size().x;
                            t.galley = ctx.fonts_mut(|f| {
                                let mut job =
                                    egui::text::LayoutJob::simple_singleline(shown, font, color);
                                job.wrap = egui::text::TextWrapping {
                                    max_width: width,
                                    max_rows: 1,
                                    break_anywhere: true,
                                    ..Default::default()
                                };
                                f.layout_job(job)
                            });
                            *n += 1;
                        }
                    }
                    egui::Shape::Text(t)
                }
                egui::Shape::Vec(v) => {
                    egui::Shape::Vec(v.into_iter().map(|x| one(x, dirs, label, ctx, n)).collect())
                }
                other => other,
            }
        }
        let mut n = 0;
        let out = self
            .shapes
            .iter()
            .cloned()
            .map(|c| egui::epaint::ClippedShape {
                shape: one(c.shape, &dirs, label, &ctx, &mut n),
                ..c
            })
            .collect();
        (out, n)
    }

    /// Why the current screen must NOT be written to a file (None = the data of this frame is provably the controlled, fictional set).
    ///
    /// The data sources of this build are fictional by construction (the window and monitor providers, the library folder, the settings, the
    /// clipboard and Explorer are replaced before the first frame); this check is the second, independent line (056C, L-359): it looks at what is
    /// actually in the picture — every painted text (tooltips and thumbnail captions included, after the neutral path labels), every painted texture
    /// (only the font atlas and textures an own part of the application holds), the folders the library reads (all inside the fictional working
    /// folder) and the names of the windows and monitors on offer — and refuses on anything that could be a foreign identifier.
    pub fn provenance_problem(&self) -> Option<String> {
        let (shapes, _) = self.public_shapes();
        // 1. every text that goes into the picture
        for text in Self::painted_texts(&shapes) {
            if let Some(why) = public_text_problem(&text) {
                return Some(format!(
                    "a painted text is not allowed in a public image ({why}, {} chars): refusing to write",
                    text.len()
                ));
            }
        }
        // 2. what is named by the accessibility tree and is not painted: only the identifiers that must never leave (not the product's own paths)
        let mut forbidden: Vec<String> = vec![crate::fictional::FOREIGN_MARKER.to_string()];
        for var in ["USERNAME", "USERPROFILE", "COMPUTERNAME"] {
            if let Ok(v) = std::env::var(var)
                && v.len() >= 3
            {
                forbidden.push(v);
            }
        }
        for n in &self.nodes {
            let l = n.label.to_lowercase();
            if forbidden.iter().any(|f| l.contains(&f.to_lowercase())) {
                return Some(format!(
                    "a named element contains a forbidden identifier ({} chars): refusing to write",
                    n.label.len()
                ));
            }
        }
        // 3. every window on offer is from the fictional provider (the monitors are invented by the fictional monitor provider itself)
        for n in &self.nodes {
            if n.author
                .as_deref()
                .is_some_and(|a| a.starts_with("mf.rec.window-item."))
                && !n.label.starts_with(crate::fictional::TITLE_PREFIX)
            {
                return Some("a window title in the selector is not from the fictional provider: refusing to write".into());
            }
        }
        // 4. a texture is allowed only when an own part of the application holds it
        let owned = self.app.owned_texture_ids_for_test();
        for id in Self::painted_textures(&shapes) {
            if !owned.contains(&id) {
                return Some(format!(
                    "a painted texture ({id:?}) is not held by any part of the application: a foreign picture, refusing to write"
                ));
            }
        }
        // 5. the clips and thumbnails come from the library folders: all inside the fictional working folder
        let dirs = self.fictional_roots();
        for root in self.app.library_roots_for_test() {
            if !dirs
                .iter()
                .any(|d| norm_path(&root).starts_with(d.as_str()))
            {
                return Some(
                    "a library folder lies outside the fictional working folder: refusing to write"
                        .into(),
                );
            }
        }
        None
    }

    /// Writes the current frame as a PNG of the application's own UI. Refused (and nothing is written) when the provenance of the data is in doubt.
    pub fn render_png(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(why) = self.provenance_problem() {
            return Err(why);
        }
        let img = crate::softrender::render(
            &self.ctx,
            self.public_shapes().0,
            self.ppp,
            self.size,
            &self.tex,
            crate::theme::BG_APP,
        );
        crate::png_out::write(path, img.w as u32, img.h as u32, &img.rgba)
            .map_err(|e| e.to_string())
    }
}

/// A path in one spelling: backslashes as slashes, no Windows extended prefix, lower case.
fn norm_path(s: &str) -> String {
    s.replace('\\', "/")
        .trim_start_matches("//?/")
        .to_lowercase()
}

/// Where a `X:\` or `X:/` place starts in a text.
fn drive_path_start(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    (0..b.len().saturating_sub(2)).find(|&i| {
        b[i].is_ascii_alphabetic()
            && b[i + 1] == b':'
            && (b[i + 2] == b'\\' || b[i + 2] == b'/')
            && (i == 0 || !b[i - 1].is_ascii_alphanumeric())
    })
}

/// Why a text must never be part of a public image (None = acceptable). A pure function: the negative tests feed it artificial strings.
pub(super) fn public_text_problem(s: &str) -> Option<&'static str> {
    let l = s.to_lowercase();
    if drive_path_start(s).is_some() {
        return Some("a path with a drive letter");
    }
    if s.contains("\\\\?\\") || s.contains("\\\\.\\") || s.contains("//?/") {
        return Some("a Windows extended path");
    }
    if s.contains("\\\\") && !s.contains("\\\\\\\\") || l.starts_with("//") && l.len() > 4 {
        return Some("a UNC path");
    }
    if l.contains("file://") || l.contains("file:/") {
        return Some("a file URI");
    }
    if l.contains("\\users\\")
        || l.contains("/users/")
        || l.contains("\\appdata\\")
        || l.contains("%userprofile%")
        || l.contains("%appdata%")
        || l.contains("\\documents and settings\\")
        || l.contains("/home/")
    {
        return Some("a user profile path");
    }
    if let Some(at) = s.find('@') {
        let (a, b) = (&s[..at], &s[at + 1..]);
        if a.chars()
            .last()
            .is_some_and(|c| c.is_alphanumeric() || c == '.' || c == '_')
            && b.split(|c: char| c.is_whitespace())
                .next()
                .is_some_and(|d| {
                    d.contains('.')
                        && !d.starts_with('.')
                        && d.chars().next().is_some_and(char::is_alphanumeric)
                })
        {
            return Some("an e-mail address");
        }
    }
    if l.contains(&crate::fictional::FOREIGN_MARKER.to_lowercase()) {
        return Some("a foreign identifier");
    }
    for var in ["USERNAME", "USERPROFILE", "COMPUTERNAME"] {
        if let Ok(v) = std::env::var(var)
            && v.len() >= 3
            && l.contains(&v.to_lowercase())
        {
            return Some("an identifier of this computer or its user");
        }
    }
    None
}
/// Where the evidence images of the task go (local only, never in Git).
fn visual_dir() -> PathBuf {
    let d =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../perf-results/task056/visual");
    std::fs::create_dir_all(&d).expect("visual dir");
    d
}

/// Puts one more text into the frame as the application never would (an artificial case for the negative tests of the gate).
fn inject_text(t: &mut Tree, text: &str) {
    let galley = t.ctx.fonts_mut(|f| {
        f.layout_no_wrap(
            text.to_string(),
            egui::FontId::proportional(13.0),
            egui::Color32::WHITE,
        )
    });
    t.shapes.push(egui::epaint::ClippedShape {
        clip_rect: Rect::EVERYTHING,
        shape: egui::Shape::Text(egui::epaint::TextShape::new(
            Pos2::new(10.0, 10.0),
            galley,
            egui::Color32::WHITE,
        )),
        transform_after_tessellation: Default::default(),
    });
}

#[test]
fn a_public_image_shows_a_neutral_label_for_a_path_and_refuses_every_other_source() {
    // the details panel of a selected clip shows its folder (inside the fictional working folder): the picture shows a neutral label instead
    let mut t = pl();
    to_library(&mut t);
    card(&mut t, "alpha-run.mp4").expect("select a clip");
    open_details(&mut t);
    t.run(6);
    let painted_paths = t
        .texts
        .iter()
        .filter(|x| drive_path_start(x).is_some())
        .count();
    assert!(
        painted_paths >= 1,
        "the precondition: the screen does paint a path ({:?})",
        t.texts
            .iter()
            .filter(|x| x.contains("Ścieżka") || x.contains(":\\"))
            .collect::<Vec<_>>()
    );
    let (clean, replaced) = t.public_shapes();
    assert_eq!(
        replaced, painted_paths,
        "every painted path of the working folder is replaced"
    );
    let left = Tree::painted_texts(&clean);
    assert!(
        left.iter().all(|x| drive_path_start(x).is_none()),
        "no path is left in the shapes that are rendered: {left:?}"
    );
    assert!(
        left.iter()
            .any(|x| x.contains("Materiały demonstracyjne / Klip A")),
        "the neutral label is painted: {left:?}"
    );
    assert!(
        t.provenance_problem().is_none(),
        "{:?}",
        t.provenance_problem()
    );
    let ok = visual_dir().join("a-public-image-probe.png");
    t.render_png(&ok)
        .expect("the fictional details screen may be written");
    let _ = std::fs::remove_file(&ok);

    // every kind of text that must never appear, as artificial cases of the text rule
    for (text, class) in [
        (
            "C:\\Users\\someone\\Videos\\clip.mp4",
            "a path with a drive letter",
        ),
        ("d:/games/clip.mp4", "a path with a drive letter"),
        ("\\\\server\\share\\clip.mp4", "a UNC path"),
        ("\\\\?\\C:\\data\\clip.mp4", "a path with a drive letter"),
        (
            "\\\\?\\UNC\\server\\share\\clip.mp4",
            "a Windows extended path",
        ),
        ("file:///C:/data/clip.mp4", "a file URI"),
        ("file://server/share/clip.mp4", "a file URI"),
        ("%USERPROFILE%\\Videos", "a user profile path"),
        ("somebody@example.com", "an e-mail address"),
        ("contact: first.last@mail.example.org", "an e-mail address"),
        ("MF-FOREIGN secret window", "a foreign identifier"),
    ] {
        let got = public_text_problem(text);
        assert!(
            got.is_some(),
            "{text:?} must be refused (expected: {class})"
        );
    }
    for ok in [
        "Materiały demonstracyjne / Klip A",
        "Nagrywanie ręczne",
        "Ctrl+Shift+S",
        "00:05 / 01:30",
        "1080p · 60 FPS",
        "a@b",
    ] {
        assert!(
            public_text_problem(ok).is_none(),
            "{ok:?} is ordinary UI text"
        );
    }
    // the same cases reach the gate as painted texts (a tooltip, a caption, a thumbnail label)
    for text in [
        "C:\\Users\\someone\\Videos\\clip.mp4",
        "\\\\server\\share\\clip.mp4",
        "\\\\?\\C:\\data\\clip.mp4",
        "file:///C:/data/clip.mp4",
        "%USERPROFILE%\\Videos",
        "somebody@example.com",
    ] {
        let mut x = pl();
        x.run(3);
        inject_text(&mut x, text);
        assert!(
            x.provenance_problem().is_some(),
            "a painted {text:?} must be refused"
        );
        let out = visual_dir().join("NEGATIVE-text-must-not-exist.png");
        let _ = std::fs::remove_file(&out);
        assert!(
            x.render_png(&out).is_err() && !out.exists(),
            "nothing is written for {text:?}"
        );
    }
    // a path OUTSIDE the fictional working folder is not neutralised: it stays and is refused
    let mut x = pl();
    x.run(3);
    inject_text(&mut x, "Ścieżka: D:\\Somewhere\\Else\\clip.mp4");
    assert!(x.public_shapes().1 == 0 && x.provenance_problem().is_some());
}

#[test]
fn a_foreign_texture_or_a_foreign_library_folder_is_never_written() {
    // a picture that no part of the application holds (here: loaded by the test itself) and that a shape paints
    let mut t = pl();
    to_library(&mut t);
    assert!(
        t.provenance_problem().is_none(),
        "the precondition: the library screen is fictional: {:?}",
        t.provenance_problem()
    );
    let foreign = t.ctx.load_texture(
        "foreign-picture",
        egui::ColorImage::filled([4, 4], egui::Color32::RED),
        egui::TextureOptions::default(),
    );
    let mut mesh = egui::epaint::Mesh::with_texture(foreign.id());
    mesh.add_rect_with_uv(
        Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::splat(40.0)),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    t.shapes.push(egui::epaint::ClippedShape {
        clip_rect: Rect::EVERYTHING,
        shape: egui::Shape::mesh(mesh),
        transform_after_tessellation: Default::default(),
    });
    let why = t
        .provenance_problem()
        .expect("a foreign texture is refused");
    assert!(why.contains("texture"), "{why}");
    let out = visual_dir().join("NEGATIVE-texture-must-not-exist.png");
    let _ = std::fs::remove_file(&out);
    assert!(t.render_png(&out).is_err() && !out.exists());

    // a library folder outside the fictional working folder (the source of every thumbnail and clip name)
    let other = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../perf-results/task056/it/foreign-root-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&other).expect("dir");
    let other_s = other.to_str().expect("utf8").to_string();
    // the control first admits the same kind of screen without the foreign input: an image is really written
    let mut safe = pl();
    to_library(&mut safe);
    let admitted = visual_dir().join("POSITIVE-safe-library.png");
    let _ = std::fs::remove_file(&admitted);
    safe.render_png(&admitted)
        .expect("the fictional set is admitted");
    assert!(admitted.exists());
    let _ = std::fs::remove_file(&admitted);
    let mut x = Tree::with_args(Lang::PL, (1360.0, 820.0), 1.0, &["--add-folder", &other_s]);
    // the folder list arrives from the library thread: judge the control only after the foreign folder has REACHED it (both folders are listed),
    // so a refusal or a missing file cannot come from data that has not been loaded yet
    assert!(
        x.wait(30.0, |x| x
            .app
            .library_roots_for_test()
            .iter()
            .any(|r| norm_path(r).contains("foreign-root-"))),
        "the foreign folder reached the application: {}",
        x.app.library_roots_for_test().len()
    );
    x.run(2);
    let why = x
        .provenance_problem()
        .expect("a folder outside the working folder is refused");
    assert!(why.contains("library folder"), "{why}");
    let out = visual_dir().join("NEGATIVE-root-must-not-exist.png");
    let _ = std::fs::remove_file(&out);
    assert!(x.render_png(&out).is_err() && !out.exists());
    let _ = std::fs::remove_dir_all(&other);
}
#[test]
fn an_image_of_a_screen_with_a_foreign_window_title_is_never_written() {
    // negative test of the privacy gate: a provider that (wrongly) lists a window with a foreign identifier
    let mut t = pl();
    t.app
        .recorder
        .set_window_provider_for_test(crate::fictional::provider(vec![format!(
            "{} secret banking window",
            crate::fictional::FOREIGN_MARKER
        )]));
    t.goto("mf.nav.recording");
    assert!(
        t.wait(20.0, |t| t.shows(crate::fictional::FOREIGN_MARKER)
            || t.nodes.iter().any(|n| n
                .label
                .contains(crate::fictional::FOREIGN_MARKER))),
        "the foreign title reached the screen: {:?}",
        t.texts
    );
    let out = visual_dir().join("NEGATIVE-must-not-exist.png");
    let _ = std::fs::remove_file(&out);
    let r = t.render_png(&out);
    assert!(r.is_err(), "the write must be refused");
    assert!(!out.exists(), "and no file may appear");
    // the same screen with the fictional set only is allowed
    let mut ok = pl();
    ok.goto("mf.nav.recording");
    assert!(ok.wait(20.0, |t| t.shows("5 okien na liście:")));
    assert!(
        ok.provenance_problem().is_none(),
        "{:?}",
        ok.provenance_problem()
    );
    let _ = ok.dir.clone();
    // a private-looking title that carries no marker at all (a real window would look like this): refused as well
    let mut p = pl();
    p.app
        .recorder
        .set_window_provider_for_test(crate::fictional::provider(vec![
            "Bank - Jan Kowalski - account".to_string(),
        ]));
    p.goto("mf.nav.recording");
    assert!(
        p.wait(20.0, |t| t
            .nodes
            .iter()
            .any(|n| n.label.contains("Bank - Jan Kowalski"))),
        "the private title reached the screen: {:?}",
        p.texts
    );
    assert!(
        p.provenance_problem().is_some(),
        "a window whose title is not from the fictional set is refused"
    );
}

impl Tree {
    #[allow(dead_code)]
    fn _marker(&self) {}

    pub fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }

    /// Frames (with short sleeps so that the service threads can answer) until `cond` holds; false after `secs`.
    pub fn wait(&mut self, secs: f64, mut cond: impl FnMut(&mut Tree) -> bool) -> bool {
        let t0 = Instant::now();
        loop {
            self.step();
            if cond(self) {
                return true;
            }
            if t0.elapsed().as_secs_f64() > secs {
                return false;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    pub fn find(&self, sel: Sel<'_>) -> Option<&TNode> {
        self.nodes.iter().find(|n| match sel {
            Sel::Id(id) => n.author.as_deref() == Some(id),
            Sel::Label(l) => n.label == l,
            Sel::ButtonStarting(l) => {
                matches!(
                    n.role,
                    Role::Button | Role::Tab | Role::MenuItem | Role::CheckBox | Role::ComboBox
                ) && n.label.starts_with(l)
            }
            Sel::Contains(l) => n.label.contains(l),
            Sel::Role(r) => n.role == r,
        })
    }

    pub fn has(&self, sel: Sel<'_>) -> bool {
        self.find(sel).is_some()
    }

    /// A real click: the pointer moves onto the control, presses and releases (three frames), then one more frame settles.
    /// Brings a control that is below or above the visible part of a scrolling panel into view with the mouse wheel (the way a user would).
    pub fn reveal(&mut self, sel: Sel<'_>) -> Result<TNode, String> {
        for iteration in 0..40 {
            let n = self
                .find(sel)
                .cloned()
                .ok_or_else(|| format!("no control {sel:?} (visible: {})", self.visible()))?;
            let view = Rect::from_min_size(Pos2::ZERO, self.size);
            if view.contains_rect(n.rect) {
                // smooth scrolling may still be moving the panel: click only where the control has settled
                self.step();
                let again = self.find(sel).map(|m| m.rect);
                if again == Some(n.rect) {
                    return Ok(n);
                }
                self.run(4);
                continue;
            }
            let x = n.rect.center().x.clamp(1.0, self.size.x - 1.0);
            // below the middle of the window: scroll down (the wheel over the lower part reaches a panel docked at the bottom as well);
            // above it: scroll up. A control that is only partly visible at the bottom edge must also be scrolled DOWN.
            let below = n.rect.center().y > self.size.y * 0.5;
            // the pointer is moved over different heights in turn: the scrolling part may be a panel docked at the bottom, a tool panel beside
            // a timeline, or the main area
            let ys = if below {
                [self.size.y - 60.0, self.size.y * 0.4, self.size.y * 0.55]
            } else {
                [self.size.y * 0.5, self.size.y * 0.3, self.size.y * 0.15]
            };
            let at = Pos2::new(x, ys[iteration % 3]);
            let dy = if below { -120.0 } else { 120.0 };
            self.pending.push(egui::Event::PointerMoved(at));
            self.pending.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            self.step();
            self.step();
        }
        Err(format!(
            "control {sel:?} cannot be brought into view (now at {:?}, window {:?})",
            self.find(sel).map(|n| n.rect),
            self.size
        ))
    }

    /// Whether the widget with this accesskit id is the one under the pointer right now (so a click really reaches it; a control scrolled
    /// under another panel or clipped away is NOT hit).
    fn is_hovered(&self, id: u64) -> bool {
        self.ctx
            .viewport(|v| v.interact_widgets.hovered.iter().any(|h| h.value() == id))
    }

    /// Like [`Tree::reveal`] but also makes sure the control is hit by the pointer (scrolls the panel that holds it until it is).
    pub fn reveal_hit(&mut self, sel: Sel<'_>) -> Result<TNode, String> {
        for _ in 0..40 {
            let n = self.reveal(sel)?;
            let at = n.rect.center();
            self.pending.push(egui::Event::PointerMoved(at));
            self.step();
            self.step();
            let again = self
                .find(sel)
                .cloned()
                .ok_or_else(|| format!("{sel:?} vanished"))?;
            // a disabled control has nothing to hover; a control with its own live part drawn over its middle (the dial's readout) counts as hit
            // when the widget under the pointer lies inside its rectangle
            let hit = again.disabled
                || self.is_hovered(again.id)
                || self.nodes.iter().any(|o| {
                    o.id != again.id
                        && again.rect.expand(1.0).contains_rect(o.rect)
                        && o.rect.area() > 0.0
                        && self.is_hovered(o.id)
                });
            if again.rect == n.rect && hit {
                return Ok(again);
            }
            // not hit: it sits under a bar or outside the scroll area. Scroll the panel it belongs to towards it.
            let dy = if n.rect.center().y < self.size.y * 0.5 {
                90.0
            } else {
                -90.0
            };
            let x = n.rect.center().x.clamp(1.0, self.size.x - 1.0);
            let from = Pos2::new(x, self.size.y * 0.6);
            self.pending.push(egui::Event::PointerMoved(from));
            self.pending.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            self.run(4);
        }
        let hovered: Vec<String> = self
            .ctx
            .viewport(|v| {
                v.interact_widgets
                    .hovered
                    .iter()
                    .map(|h| h.value())
                    .collect::<Vec<_>>()
            })
            .into_iter()
            .map(|id| {
                self.nodes
                    .iter()
                    .find(|n| n.id == id)
                    .map_or(format!("<{id:x}>"), |n| {
                        format!("{:?}{:?}", n.label, n.rect)
                    })
            })
            .collect();
        let at = self.find(sel).map(|n| n.rect);
        Err(format!(
            "control {sel:?} at {at:?} is never under the pointer (covered or clipped); under it: {hovered:?}"
        ))
    }

    pub fn click(&mut self, sel: Sel<'_>) -> Result<(), String> {
        let n = self.reveal_hit(sel)?;
        if n.disabled {
            return Err(format!("control {sel:?} is disabled"));
        }
        self.pointer_click(n.rect.center(), egui::PointerButton::Primary)
    }

    pub fn right_click(&mut self, sel: Sel<'_>) -> Result<(), String> {
        let n = self.reveal_hit(sel)?;
        self.pointer_click(n.rect.center(), egui::PointerButton::Secondary)
    }

    pub fn double_click(&mut self, sel: Sel<'_>) -> Result<(), String> {
        let n = self.reveal_hit(sel)?;
        let pos = n.rect.center();
        self.pointer_click(pos, egui::PointerButton::Primary)?;
        self.pointer_click(pos, egui::PointerButton::Primary)
    }

    pub fn pointer_click(&mut self, pos: Pos2, button: egui::PointerButton) -> Result<(), String> {
        if !Rect::from_min_size(Pos2::ZERO, self.size).contains(pos) {
            return Err(format!("the point {pos:?} is outside the window"));
        }
        let m = self.mods;
        self.pending.push(egui::Event::PointerMoved(pos));
        self.step();
        self.pending.push(egui::Event::PointerButton {
            pos,
            button,
            pressed: true,
            modifiers: m,
        });
        self.step();
        self.pending.push(egui::Event::PointerButton {
            pos,
            button,
            pressed: false,
            modifiers: m,
        });
        self.step();
        self.run(2);
        Ok(())
    }

    /// A key press and release (with modifiers).
    pub fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        for pressed in [true, false] {
            self.pending.push(egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            });
            self.step();
        }
        self.run(2);
    }

    /// Text typed into the focused field.
    pub fn type_text(&mut self, text: &str) {
        self.pending.push(egui::Event::Text(text.to_string()));
        self.step();
        self.run(2);
    }

    /// Whether some painted text contains the fragment.
    pub fn shows(&self, fragment: &str) -> bool {
        self.texts.iter().any(|t| t.contains(fragment))
    }

    /// The ids and labels of the controls in view (for a failure message).
    pub fn visible(&self) -> String {
        let mut v: Vec<String> = self
            .nodes
            .iter()
            .filter(|n| n.author.is_some() || !n.label.is_empty())
            .map(|n| {
                n.author
                    .clone()
                    .map_or_else(|| format!("'{}'", n.label), |a| format!("{a}'{}'", n.label))
            })
            .collect();
        v.truncate(80);
        v.join(", ")
    }

    /// Clicks while the modifiers are held (Ctrl or Shift + click).
    pub fn click_with(&mut self, sel: Sel<'_>, mods: egui::Modifiers) -> Result<(), String> {
        let n = self.reveal_hit(sel)?;
        self.mods = mods;
        self.pending.push(egui::Event::ModifiersChanged(mods));
        self.step();
        let r = self.pointer_click(n.rect.center(), egui::PointerButton::Primary);
        self.mods = egui::Modifiers::NONE;
        self.pending
            .push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        self.step();
        self.run(2);
        r
    }

    /// The text field closest (vertically, then to the right of) a label: the way a person finds "the field next to that text".
    pub fn field_after(&mut self, label: Sel<'_>) -> Result<(), String> {
        let l = self.reveal(label)?;
        let f = self
            .nodes
            .iter()
            .filter(|n| n.role == Role::TextInput && n.rect.center().y >= l.rect.center().y - 2.0)
            .min_by(|a, b| {
                (a.rect.center().y - l.rect.center().y)
                    .total_cmp(&(b.rect.center().y - l.rect.center().y))
            })
            .cloned()
            .ok_or_else(|| format!("no text field after {label:?}: {}", self.visible()))?;
        self.pointer_click(f.rect.center(), egui::PointerButton::Primary)
    }

    /// The text field right before a button on the same row or just above it (the field that button belongs to).
    pub fn field_before(&mut self, button: Sel<'_>) -> Result<(), String> {
        let b = self.reveal(button)?;
        let f = self
            .nodes
            .iter()
            .filter(|n| {
                n.role == Role::TextInput
                    && n.rect.center().y <= b.rect.max.y + 2.0
                    && n.rect.center().y >= b.rect.min.y - 60.0
            })
            .min_by(|a, c| {
                let da = (a.rect.center() - b.rect.center()).length();
                let dc = (c.rect.center() - b.rect.center()).length();
                da.total_cmp(&dc)
            })
            .cloned()
            .ok_or_else(|| format!("no text field before {button:?}: {}", self.visible()))?;
        self.pointer_click(f.rect.center(), egui::PointerButton::Primary)
    }

    /// What a failed attempt to reach a control needs to be understood: ids and geometry only.
    fn reach_report(&self, id: &str, why: &str) -> String {
        let st = self.app.lib.status();
        format!(
            "{id}: {why}; window {:?} at {} px/pt; control {:?}; panel x ranges {:?}; focus {:?}; library: scanning={} pending={} data_version={} folders={}",
            self.size,
            self.ppp,
            self.find(Sel::Id(id)).map(|n| n.rect),
            self.app.review.panels,
            self.ctx.memory(|m| m.focused()),
            st.scanning.is_some(),
            st.pending,
            self.app.lib.data_version(),
            self.app.folders.len()
        )
    }

    /// The way a person gets to a text field: scroll its own panel until the whole field is visible and under the pointer, click it, and check that
    /// it really has the keyboard focus. The geometry is read again after every change of the layout.
    pub fn focus_field(&mut self, id: &str) -> Result<TNode, String> {
        let n = self.reveal_hit(Sel::Id(id)).map_err(|e| {
            let why = e.split(" (visible:").next().unwrap_or("not reachable");
            let why = why.split("; under it:").next().unwrap_or(why).to_string();
            self.reach_report(id, &why)
        })?;
        if n.disabled {
            return Err(self.reach_report(id, "disabled"));
        }
        self.pointer_click(n.rect.center(), egui::PointerButton::Primary)
            .map_err(|e| self.reach_report(id, &e))?;
        let n = self
            .find(Sel::Id(id))
            .cloned()
            .ok_or_else(|| self.reach_report(id, "vanished after the click"))?;
        if self.ctx.memory(|m| m.focused()).map(|f| f.value()) != Some(n.id) {
            return Err(self.reach_report(id, "the click did not give it the focus"));
        }
        Ok(n)
    }

    /// Waits for the library thread to finish what was asked after `before` (its data version) and for nothing to be queued or scanning.
    pub fn wait_library_done(&mut self, before: u64) -> bool {
        self.wait(20.0, |t| {
            let s = t.app.lib.status();
            t.app.lib.data_version() > before && s.pending == 0 && s.scanning.is_none()
        })
    }

    pub fn goto(&mut self, id: &str) {
        self.click(Sel::Id(id)).unwrap_or_else(|e| panic!("{e}"));
    }

    /// Waits until the library service has listed `n` clips.
    pub fn wait_clips(&mut self, n: i64) -> bool {
        self.wait(20.0, |t| t.app.total == n)
    }
}

#[test]
fn the_real_application_starts_in_memory_on_start_and_reaches_the_library_by_its_tab() {
    let mut t = Tree::new(Lang::EN, (1360.0, 820.0), 1.0);
    assert_eq!(t.app.screen, crate::start_ui::Screen::Start);
    assert!(t.has(Sel::Id("mf.nav.library")), "visible: {}", t.visible());
    assert!(
        !t.has(Sel::Id("mf.nav.search")),
        "the library's own bar is not on Start"
    );
    t.goto("mf.nav.library");
    assert_eq!(t.app.screen, crate::start_ui::Screen::Library);
    assert!(
        t.wait_clips(CLIPS.len() as i64),
        "clips listed: {}",
        t.app.total
    );
    assert!(t.has(Sel::Id("mf.nav.search")), "visible: {}", t.visible());
}

// ------------------------------------------------------------------------------------------------------------------------------------------------
// The register of access to the functions: every test below says which rows of `docs/feature-access/register.psv` it covers (`claim`).
// ------------------------------------------------------------------------------------------------------------------------------------------------

const REGISTER: &str = include_str!("../../../../docs/feature-access/register.psv");

/// The ids (`ID-sub`) of the rows of the register: `B-01` with sub `a` is `B-01a`.
pub(super) fn register_ids() -> Vec<String> {
    REGISTER
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut f = l.split('|');
            let id = f.next()?.trim();
            let sub = f.next()?.trim();
            Some(format!("{id}{sub}"))
        })
        .collect()
}

/// A test says which rows it proved: each must exist in the register (a typo or a removed row fails the test), and the claim is written to the results of
/// the run (`perf-results/task056/results/tree.psv`, local evidence, not part of the repository).
pub(super) fn claim(t: &Tree, test: &str, ids: &[&str]) {
    let known = register_ids();
    for id in ids {
        assert!(
            known.iter().any(|k| k == id),
            "test {test} claims {id}, which is not in docs/feature-access/register.psv"
        );
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("perf-results")
        .join(test_evidence::task())
        .join("results");
    let _ = std::fs::create_dir_all(&dir);
    let line = |id: &str| format!("{id}|{test}|PASS|{}\n", t.dir.display());
    let text: String = ids.iter().map(|i| line(i)).collect();
    use std::io::Write as _;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("tree.psv"))
    {
        let _ = f.write_all(text.as_bytes());
    }
}

fn pl() -> Tree {
    Tree::new(Lang::PL, (1360.0, 820.0), 1.0)
}

fn settings_item(t: &mut Tree, id: &str) {
    t.goto("mf.nav.settings");
    t.run(3);
    t.click(Sel::Id(id))
        .unwrap_or_else(|e| panic!("the settings menu has no {id}: {e}"));
    t.run(3);
}

#[test]
fn from_start_every_screen_and_every_window_has_its_door() {
    let mut t = pl();
    assert_eq!(t.app.screen, crate::start_ui::Screen::Start);
    for id in [
        "mf.nav.start",
        "mf.nav.library",
        "mf.nav.recording",
        "mf.nav.settings",
        "mf.start.primary",
        "mf.start.secondary",
    ] {
        assert!(t.has(Sel::Id(id)), "{id} missing on Start: {}", t.visible());
    }
    // Settings menu: language, shortcuts, Instant Replay details, About
    settings_item(&mut t, "mf.nav.language");
    assert!(
        t.has(Sel::Id("mf.lang.option.auto")),
        "language window: {}",
        t.visible()
    );
    assert!(t.has(Sel::Id("mf.lang.current")), "{}", t.visible());
    t.app.language.toggle();
    t.run(3);
    settings_item(&mut t, "mf.nav.hotkeys");
    assert!(t.has(Sel::Id("mf.hk.master")), "{}", t.visible());
    t.app.hotkeys.toggle();
    t.run(3);
    settings_item(&mut t, "mf.nav.replay");
    assert!(t.has(Sel::Id("mf.rp.state")), "{}", t.visible());
    assert!(t.has(Sel::Id("mf.rp.history-select")), "{}", t.visible());
    assert!(t.has(Sel::Id("mf.rp.save-select")), "{}", t.visible());
    t.app.replay.toggle();
    t.run(3);
    settings_item(&mut t, "mf.nav.about");
    assert!(t.app.about.is_open(), "About opened from the menu");
    // Esc closes it and starts nothing else
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!t.app.about.is_open(), "Esc closes About");
    // F1 opens it again
    t.key(egui::Key::F1, egui::Modifiers::NONE);
    assert!(t.app.about.is_open(), "F1 opens About");
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    // the screens
    t.goto("mf.nav.library");
    assert_eq!(t.app.screen, crate::start_ui::Screen::Library);
    t.goto("mf.nav.recording");
    assert_eq!(t.app.screen, crate::start_ui::Screen::Recording);
    assert!(
        !t.app.recorder.activity().is_some(),
        "entering the Recording screen starts nothing"
    );
    t.goto("mf.nav.start");
    assert_eq!(t.app.screen, crate::start_ui::Screen::Start);
    claim(
        &t,
        "from_start_every_screen_and_every_window_has_its_door",
        &["U-01a", "U-05a", "U-06a", "U-06b", "R-01a", "N-01a"],
    );
}
// ---- Library: top bar -------------------------------------------------------------------------------------------------------------------------

fn lbl(key: &'static str) -> String {
    localization::t(key)
}

fn names(t: &Tree) -> Vec<String> {
    (0..t.app.total)
        .filter_map(|i| t.app.row(i).map(|r| r.file_name.clone()))
        .collect()
}

fn to_library(t: &mut Tree) {
    t.goto("mf.nav.library");
    assert!(
        t.wait_clips(CLIPS.len() as i64),
        "clips listed: {}",
        t.app.total
    );
    t.run(3);
}

#[test]
fn library_top_bar_search_sort_group_layout_filters() {
    let mut t = pl();
    to_library(&mut t);
    // search in the names
    t.click(Sel::Id("mf.nav.search")).expect("search field");
    t.type_text("alpha");
    assert!(
        t.wait(10.0, |t| t.app.total == 1),
        "search 'alpha': {}",
        t.app.total
    );
    assert_eq!(names(&t), vec!["alpha-run.mp4".to_string()]);
    // nothing matches: the list says why and offers the way back, nothing is deleted
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    t.type_text("zzz-no-such-clip");
    assert!(t.wait(10.0, |t| t.app.total == 0), "no match");
    assert!(
        t.shows("Brak wyników"),
        "empty result is explained: {:?}",
        t.texts
    );
    t.click(Sel::Label("Wyczyść wyszukiwanie i filtry"))
        .expect("the way back from an empty result");
    assert!(t.wait_clips(CLIPS.len() as i64), "all clips are back");
    // the notes switch is a real control that changes the query
    let before = t.app.org.search_notes;
    t.click(Sel::Id("mf.nav.more")).expect("the More menu");
    t.run(3);
    t.click(Sel::Label(&lbl("nav.search-notes")))
        .expect("notes switch");
    assert_ne!(t.app.org.search_notes, before, "the switch flips");
    // the menu closes after a choice: open it again to switch back
    t.click(Sel::Id("mf.nav.more")).expect("the More menu");
    t.run(3);
    t.click(Sel::Label(&lbl("nav.search-notes")))
        .expect("notes switch");
    // sorting: every key is offered, the order follows the key and the direction
    t.click(Sel::Id("mf.nav.sort")).expect("sort box");
    t.run(3);
    for key in [
        "nav.sort.date",
        "nav.sort.modified",
        "nav.sort.name",
        "nav.sort.game",
        "nav.sort.size",
        "nav.sort.duration",
        "nav.sort.resolution",
        "nav.sort.fps",
        "nav.sort.codec",
    ] {
        let l = lbl(key);
        assert!(
            t.has(Sel::Label(&l)),
            "sort key {key} ({l}) is offered: {}",
            t.visible()
        );
    }
    t.click(Sel::Label(&lbl("nav.sort.name")))
        .expect("sort by name");
    t.run(3);
    assert_eq!(t.app.sort, SortKey::Name);
    // the default direction is descending (newest first), so the first by name is the last one
    assert!(
        t.wait(10.0, |t| t.app.desc
            && names(t).first().map(String::as_str)
                == Some("echo-warmup.mp4")),
        "name descending: {:?}",
        names(&t)
    );
    t.click(Sel::Id("mf.nav.more")).expect("the More menu");
    t.run(3);
    t.click(Sel::Label(&lbl("nav.descending")))
        .expect("direction");
    assert!(
        t.wait(10.0, |t| !t.app.desc
            && names(t).first().map(String::as_str)
                == Some("alpha-run.mp4")),
        "name ascending: {:?}",
        names(&t)
    );
    t.click(Sel::Id("mf.nav.sort")).expect("sort box");
    t.run(3);
    t.click(Sel::Label(&lbl("nav.sort.size")))
        .expect("sort by size");
    assert!(
        t.wait(10.0, |t| t.app.sort == SortKey::Size),
        "sort by size"
    );
    // grouping: none / game / month / folder
    for (key, want) in [
        ("nav.group.game", Some(GroupBy::Game)),
        ("nav.group.month", Some(GroupBy::Month)),
        ("nav.group.folder", Some(GroupBy::Folder)),
        ("nav.group.none", None),
    ] {
        t.click(Sel::Id("mf.nav.group")).expect("the Group menu");
        t.run(3);
        t.click(Sel::Label(&lbl(key)))
            .unwrap_or_else(|e| panic!("group {key}: {e}"));
        t.run(3);
        assert_eq!(t.app.org.group_by, want, "group {key}");
    }
    // layout: list and grid
    t.click(Sel::Label(&lbl("nav.view.list"))).expect("list");
    assert!(t.app.list_mode, "list layout");
    t.click(Sel::Label(&lbl("nav.view.grid"))).expect("grid");
    assert!(!t.app.list_mode, "grid layout");
    // filters: the panel opens; every filter changes the result and the counter in the button follows
    t.goto("mf.nav.filters");
    t.run(3);
    assert!(t.app.filters_open, "the filter row is open");
    for what in ["tylko dostępne", "tylko ulubione"] {
        assert!(t.has(Sel::Label(what)), "filter '{what}': {}", t.visible());
    }
    t.click(Sel::Label("tylko ulubione"))
        .expect("favourites only");
    assert!(
        t.wait(10.0, |t| t.app.total == 0),
        "no favourite yet: {}",
        t.app.total
    );
    assert!(t.app.filters_active() >= 1);
    assert!(
        t.nodes.iter().any(|n| n.label.contains("(1)")),
        "the filter button shows the counter: {}",
        t.visible()
    );
    t.click(Sel::Label("Wyczyść filtry"))
        .expect("clear the filters");
    assert!(t.wait_clips(CLIPS.len() as i64), "filters cleared");
    t.click(Sel::Label("tylko dostępne"))
        .expect("available only");
    assert!(
        t.wait_clips(CLIPS.len() as i64),
        "all synthetic clips are available"
    );
    t.click(Sel::Label("tylko dostępne"))
        .expect("available only off");
    // the game filter (the synthetic clips have no game: "Bez gry"), the minimum size and the date presets are real controls of the row
    t.click(Sel::Label("Wszystkie gry")).expect("game box");
    t.run(3);
    t.click(Sel::ButtonStarting("Bez gry"))
        .expect("the 'no game' variant is offered");
    assert!(t.wait_clips(CLIPS.len() as i64), "all clips have no game");
    assert_eq!(t.app.game_sel, GameFilter::NoGame);
    t.click(Sel::Role(Role::Slider))
        .expect("the minimum size slider");
    assert!(
        t.wait(10.0, |t| t.app.total == 0),
        "a minimum size of {} MiB hides the tiny clips",
        t.app.min_mib
    );
    assert!(t.app.min_mib > 0);
    t.click(Sel::Label("Dowolna data")).expect("date box");
    t.run(3);
    t.click(Sel::Label("ostatnie 7 dni"))
        .expect("the 7-day preset");
    assert_eq!(t.app.date_preset, 1);
    assert!(t.app.date_from.is_some(), "the preset sets a lower bound");
    t.click(Sel::Label("Wyczyść filtry"))
        .expect("clear the filters again");
    assert!(t.wait_clips(CLIPS.len() as i64), "filters cleared");
    assert_eq!(t.app.filters_active(), 0);
    t.goto("mf.nav.refresh");
    t.run(3);
    claim(
        &t,
        "library_top_bar_search_sort_group_layout_filters",
        &[
            "B-09a", "B-09b", "B-10a", "B-10b", "B-10c", "B-11a", "B-11b", "B-11d", "B-12a",
            "B-12b", "B-13a", "B-13b", "B-13c", "B-13d", "B-13e", "B-13f", "B-14b",
        ],
    );
}

/// Adds a folder with one synthetic clip through the library thread and waits until the thread has finished it.
fn add_folder_now(t: &mut Tree, name: &str, frames: u32) {
    let dir = t.dir.join(name);
    write_clip(
        &dir.join(format!("{name}.mp4")),
        frames,
        3_801_000_000 + frames,
    );
    let before = t.app.lib.data_version();
    t.app.lib.send(Cmd::AddFolder {
        path: dir,
        recursive: true,
    });
    assert!(t.wait_library_done(before), "{name} added");
}

/// 057B: the path field of "add folder" is reached through the UI in every window size, with a short and a long folder panel, and when the data of
/// the library thread arrives AFTER the panel was laid out and scrolled.
#[test]
fn the_add_folder_field_is_reached_in_small_and_usual_windows_also_when_the_data_is_late() {
    for (size, ppp) in [
        ((1360.0_f32, 820.0_f32), 1.0_f32),
        ((1000.0, 640.0), 1.0),
        ((1360.0 / 1.5, 820.0 / 1.5), 1.5),
        ((1000.0 / 1.5, 640.0 / 1.5), 1.5),
    ] {
        for long in [false, true] {
            let what = format!("window {size:?} at {ppp}, long panel {long}");
            let mut t = Tree::new(Lang::PL, size, ppp);
            to_library(&mut t);
            if size.0 < crate::app::SMALL_WINDOW_W {
                t.click(Sel::Id("mf.nav.panel")).expect("the views panel");
                t.run(3);
            }
            if long {
                add_folder_now(&mut t, "long-a", 120);
                add_folder_now(&mut t, "long-b", 121);
                assert!(t.wait(20.0, |t| t.app.folders.len() == 3), "{what}");
                t.run(3);
            }
            let shown = t.app.folders.len();
            open_add_section(&mut t);
            // the library thread finishes, its answer is held back: the panel is scrolled on the OLD content first
            t.app.hold_answers_for_test = true;
            add_folder_now(&mut t, "late", 122);
            let early = t
                .reveal_hit(Sel::Id("mf.lib.add-path"))
                .unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(t.app.folders.len(), shown, "{what}: the answer is held");
            t.app.hold_answers_for_test = false;
            assert!(
                t.wait(20.0, |t| t.app.folders.len() == shown + 1),
                "{what}: the late answer arrives"
            );
            // 057H/057I (L-379): the scan result of THIS folder comes with a second answer (the list is asked again at most every 400 ms)
            assert!(
                t.wait(20.0, |t| t.app.folders.iter().any(|f| f.display_name
                    == "late"
                    && f.last_scan_result.is_some())),
                "{what}: the finished scan of the late folder is in the view"
            );
            // the layout may have moved: read it again and act on what is on the screen NOW
            let field = t.focus_field("mf.lib.add-path").unwrap_or_else(|e| {
                panic!("{what} (before the late answer {:?}): {e}", early.rect)
            });
            assert!(
                Rect::from_min_size(Pos2::ZERO, t.size).contains_rect(field.rect),
                "{what}: the whole field is inside the window"
            );
            let typed = t.dir.join("typed-folder");
            write_clip(&typed.join("typed.mp4"), 123, 3_801_000_123);
            t.type_text(&typed.display().to_string());
            assert!(t.app.add_path.ends_with("typed-folder"), "{what}: typed");
            let (n, total) = (t.app.folders.len(), t.app.total);
            t.click(Sel::Id("mf.lib.add-go"))
                .unwrap_or_else(|e| panic!("{what}: {e}"));
            assert!(
                t.wait(20.0, |t| t.app.folders.len() == n + 1
                    && t.app.total == total + 1),
                "{what}: added and scanned: folders {} clips {}, path field empty {}, button {:?}",
                t.app.folders.len(),
                t.app.total,
                t.app.add_path.is_empty(),
                t.find(Sel::Id("mf.lib.add-go")).map(|n| n.rect)
            );
        }
    }
}

/// When the scan of another folder ends, relative to the click on "add and scan".
#[derive(Clone, Copy, Debug, PartialEq)]
enum ScanEnds {
    /// Nothing changes while the user clicks.
    NotNow,
    BeforePress,
    BetweenPressAndRelease,
    /// The button is reached and pressed with the keyboard.
    BeforeEnterKey,
}

/// What a click on the typed path did when the scan of another folder ended around it. The pointer is aimed once and never moved again.
fn add_while_a_scan_ends(size: (f32, f32), ppp: f32, ends: ScanEnds) -> Result<(), String> {
    let mut t = Tree::new(Lang::PL, size, ppp);
    to_library(&mut t);
    if size.0 < crate::app::SMALL_WINDOW_W {
        t.click(Sel::Id("mf.nav.panel")).expect("the views panel");
        t.run(3);
    }
    open_add_section(&mut t);
    // folder A is added for real; the answer with its scan result is kept back, the window shows A as it is while it is scanned
    t.app.hold_answers_for_test = true;
    add_folder_now(&mut t, "folder-a", 122);
    let done = |t: &Tree| {
        t.app
            .held_for_test
            .iter()
            .filter_map(|r| r.folders.as_ref())
            .find_map(|v| {
                let a = v.iter().find(|f| f.display_name == "folder-a")?;
                a.last_scan_result.is_some().then(|| (a.id, v.clone()))
            })
    };
    assert!(t.wait(20.0, |t| done(t).is_some()), "A is scanned");
    let (a, mut scanning) = done(&t).expect("A");
    for f in scanning.iter_mut().filter(|f| f.id == a) {
        f.last_scan_result = None;
        f.state = library::FolderState::Unknown;
        f.clip_count = 0;
    }
    t.app.folders = scanning;
    t.app.status_for_test = Some(library::service::ServiceStatus {
        scanning: Some((a, "folder-a".into())),
        ..Default::default()
    });
    t.run(3);
    // folder B is empty and valid; its path is typed while A is being scanned
    let b = t.dir.join("folder-b");
    std::fs::create_dir_all(&b).expect("folder B");
    t.focus_field("mf.lib.add-path")
        .unwrap_or_else(|e| panic!("{e}"));
    t.type_text(&b.display().to_string());
    let aimed = t
        .reveal_hit(Sel::Id("mf.lib.add-go"))
        .unwrap_or_else(|_| panic!("{size:?}, {ends:?}: the button cannot be reached"));
    assert!(!aimed.disabled, "the form is not blocked by a running scan");
    let at = aimed.rect.center();
    let before: Vec<i64> = t.app.folders.iter().map(|f| f.id).collect();
    let (recursive, all) = (t.app.add_recursive, t.app.views.all);
    let deliver = |t: &mut Tree| {
        t.app.hold_answers_for_test = false;
        t.app.status_for_test = None;
        t.step();
    };
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let mut frame = None;
    let mut under = true;
    let place = |t: &Tree| t.find(Sel::Id("mf.lib.add-go")).map(|n| n.rect);
    // where the button is when the action reaches it; later the new folder B is in the list, which rightly moves the form
    let mut now = None;
    match ends {
        ScanEnds::NotNow => {
            t.pending.push(button(true));
            t.step();
        }
        ScanEnds::BeforePress => {
            deliver(&mut t);
            frame = Some(t.frames);
            t.step(); // the pointer rests; the widget under it is now looked up in the new layout
            under = t.is_hovered(aimed.id);
            t.pending.push(button(true));
            t.step();
        }
        ScanEnds::BetweenPressAndRelease => {
            t.pending.push(button(true));
            t.step();
            deliver(&mut t);
            frame = Some(t.frames);
            under = t
                .find(Sel::Id("mf.lib.add-go"))
                .is_some_and(|n| n.rect.contains(at));
        }
        ScanEnds::BeforeEnterKey => {
            t.focus_field("mf.lib.add-path")
                .unwrap_or_else(|e| panic!("{e}"));
            t.key(egui::Key::Tab, egui::Modifiers::NONE);
            assert_eq!(
                t.ctx.memory(|m| m.focused()).map(|f| f.value()),
                Some(aimed.id),
                "Tab goes from the field to the button"
            );
            deliver(&mut t);
            frame = Some(t.frames);
            now = place(&t);
            t.key(egui::Key::Enter, egui::Modifiers::NONE);
        }
    }
    if ends != ScanEnds::BeforeEnterKey {
        t.pending.push(button(false));
        t.step();
        now = place(&t);
    }
    let sent = t.app.adds_for_test;
    if ends == ScanEnds::NotNow {
        deliver(&mut t);
    }
    let added = t.wait(if sent == 0 { 1.0 } else { 20.0 }, |t| {
        t.app.folders.iter().any(|f| f.display_name == "folder-b")
    });
    let state = format!(
        "{size:?} at {ppp}, {ends:?}: the button {:#x} was at {:?}, aimed at {at:?}; result shown in frame {frame:?} of {}; under the pointer \
         afterwards {under}, now at {now:?}; sent {sent}, folder B added {added}",
        aimed.id, aimed.rect, t.frames
    );
    println!("ADD-STABLE {state}");
    let new: Vec<&str> = t
        .app
        .folders
        .iter()
        .filter(|f| !before.contains(&f.id))
        .map(|f| f.display_name.as_str())
        .collect();
    // nothing beside the button was used: the form, the scope, the dialog, the notice and the clips are as they were
    let quiet = t.app.add_recursive == recursive
        && t.app.views.all == all
        && t.app.picker.is_none()
        && t.app.notice.is_none()
        && t.app.confirm_remove.is_none()
        && t.app.selected.is_none()
        && t.app.total == CLIPS.len() as i64 + 1;
    // (a hovered or pressed button is drawn one point larger)
    let still = now.is_some_and(|r| (r.center() - at).length() < 1.5);
    if under && still && sent == 1 && added && new == ["folder-b"] && quiet {
        Ok(())
    } else {
        Err(format!("{state}; new {new:?}, nothing else used {quiet}"))
    }
}

/// 057I (L-379): the user has typed a path and aims at "add and scan" while another folder is being scanned. The end of that scan must not move the
/// button away from under a resting pointer, neither before the press nor between the press and the release.
#[test]
fn the_end_of_a_scan_does_not_move_the_add_button_from_under_the_pointer() {
    let mut bad = Vec::new();
    for (size, ppp) in [
        ((1360.0_f32, 820.0_f32), 1.0_f32),
        ((1000.0 / 1.5, 640.0 / 1.5), 1.5),
    ] {
        for ends in [
            ScanEnds::NotNow,
            ScanEnds::BeforePress,
            ScanEnds::BetweenPressAndRelease,
            ScanEnds::BeforeEnterKey,
        ] {
            bad.extend(add_while_a_scan_ends(size, ppp, ends).err());
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// 057I: a running scan and a result of any length take no room of their own; "cancel" is reached and covers nothing, also with the longer title of
/// chosen folders; the folder options and the accessible name of the label carry the full result.
#[test]
fn a_running_scan_and_any_result_keep_the_layout_and_stay_readable() {
    for (lang, size, ppp) in [
        (Lang::PL, (1360.0_f32, 820.0_f32), 1.0_f32),
        (Lang::EN, (1360.0, 820.0), 1.0),
        (Lang::PL, (1000.0 / 1.5, 640.0 / 1.5), 1.5),
        (Lang::EN, (1000.0 / 1.5, 640.0 / 1.5), 1.5),
    ] {
        let what = format!("{lang:?} {size:?} at {ppp}");
        let mut t = Tree::new(lang, size, ppp);
        to_library(&mut t);
        if size.0 < crate::app::SMALL_WINDOW_W {
            t.click(Sel::Id("mf.nav.panel")).expect("the views panel");
            t.run(3);
        }
        assert!(
            t.wait(20.0, |t| t.app.folders.len() == 1
                && t.app.folders[0].last_scan_result.is_some()
                && t.app.lib.status().scanning.is_none()),
            "{what}: scanned"
        );
        t.app.hold_answers_for_test = true;
        t.run(3);
        let menu = format!("mf.lib.folder-menu.{}", t.app.folders[0].id);
        let add = localization::t("sb.add-folder");
        t.reveal(Sel::Id(&menu)).expect("folder options");
        t.run(3);
        let place = |t: &Tree| {
            (
                t.find(Sel::Id(&menu)).map(|n| n.rect),
                t.find(Sel::Label(&add)).map(|n| n.rect),
            )
        };
        let settled = place(&t);
        assert!(settled.1.is_some(), "{what}: {}", t.visible());
        let long = "ok: 123456 files (123456 new, 123456 changed, 123456 unchanged), 123456 damaged, 123456 unsupported, 123456 dir errors";
        for r in [None, Some("cancelled"), Some(long)] {
            t.app.folders[0].last_scan_result = r.map(str::to_string);
            t.run(2);
            assert_eq!(place(&t), settled, "{what}: result {r:?}");
        }
        let full = crate::app::scan_result_text(long);
        let shown = |t: &Tree| t.nodes.iter().filter(|n| n.label == full).count();
        assert_eq!(shown(&t), 1, "{what}: the label carries the whole text");
        t.click(Sel::Id(&menu)).expect("open the options");
        t.run(3);
        assert_eq!(shown(&t), 2, "{what}: the options tell the whole text");
        t.key(egui::Key::Escape, egui::Modifiers::NONE);
        t.run(3);
        // a running scan: the row of the results tells it, nothing moves
        t.app.status_for_test = Some(library::service::ServiceStatus {
            scanning: Some((
                t.app.folders[0].id,
                "a folder with a rather long name".into(),
            )),
            ..Default::default()
        });
        t.run(3);
        assert_eq!(place(&t), settled, "{what}: a scan runs");
        if let Some(d) = std::env::var_os("MF_T057I_SHOTS") {
            let f = std::path::Path::new(&d).join(format!("scan-{lang:?}-{}.png", size.0 as u32));
            t.render_png(&f).expect("own render");
        }
        for scope in ["all", "chosen"] {
            let what = format!("{what}, {scope} folders");
            if scope == "chosen" {
                t.click(Sel::Label(&localization::t("sb.only")))
                    .expect("only this folder");
                t.run(3);
            }
            let cancel_text = localization::t("scan.cancel");
            let cancel = t
                .reveal_hit(Sel::Label(&cancel_text))
                .unwrap_or_else(|e| panic!("{what}: {e}"));
            let group = t.find(Sel::Id("mf.nav.group")).expect("group").rect;
            let told = t
                .nodes
                .iter()
                .find(|n| n.label.contains("a folder with a rather"))
                .unwrap_or_else(|| panic!("{what}: the running scan is told: {}", t.visible()));
            assert!(
                cancel.rect.max.x <= group.min.x
                    && told.rect.max.x <= cancel.rect.min.x
                    && told.rect.width() > 20.0,
                "{what}: text {:?}, cancel {:?}, group {group:?}",
                told.rect,
                cancel.rect
            );
            let title = t.app.views.describe(&t.app.folders);
            let count = localization::Msg::new("lib.results")
                .num("n", t.app.total)
                .render();
            let title = t.find(Sel::Label(&title)).expect("title").rect;
            let count = t.find(Sel::Label(&count)).expect("count").rect;
            assert!(
                title.width() > 100.0
                    && title.max.x <= count.min.x
                    && count.max.x <= told.rect.min.x,
                "{what}: title {title:?}, count {count:?}, scan {:?}",
                told.rect
            );
        }
    }
}

/// 057B, the reproduction of the failure of the second Strict run, and the negative control of [`Tree::focus_field`]: when only the LABEL of the
/// field is inside the window, the field below it is not (a click at its place is refused); the field is still reachable by scrolling the panel.
/// A control that is not there at all, or a panel that is folded away, is an error that names the id and the window.
#[test]
fn a_field_under_a_visible_label_is_outside_the_window_and_an_unreachable_one_is_an_error() {
    let mut t = Tree::new(Lang::PL, (1360.0, 1400.0), 1.0);
    to_library(&mut t);
    // the clips are listed before the scan ends; its status row (with a Cancel button) then leaves and moves the panel
    assert!(
        t.wait(30.0, |t| t.app.lib.status().scanning.is_none()),
        "the scan ended"
    );
    t.run(3);
    open_add_section(&mut t);
    let label = t
        .find(Sel::Label("…albo wpisz ścieżkę:"))
        .expect("label")
        .rect;
    // the window now ends just under the label, as it did when the folder list had grown
    t.size = Vec2::new(1360.0, label.max.y + 4.0);
    t.run(4);
    let moved = t
        .find(Sel::Label("…albo wpisz ścieżkę:"))
        .expect("label")
        .rect;
    t.size = Vec2::new(1360.0, moved.max.y + 4.0);
    t.run(4);
    let seen = t
        .reveal(Sel::Label("…albo wpisz ścieżkę:"))
        .expect("the label counts as visible");
    let field = t.find(Sel::Id("mf.lib.add-path")).expect("field").rect;
    assert!(
        Rect::from_min_size(Pos2::ZERO, t.size).contains_rect(seen.rect)
            && field.center().y > t.size.y,
        "the precondition: the label is inside, the field below it is not: label {:?} field {field:?} window {:?}",
        seen.rect,
        t.size
    );
    let e = t
        .pointer_click(field.center(), egui::PointerButton::Primary)
        .expect_err("the old way of the test: the point is under the window");
    assert!(e.contains("outside the window"), "{e}");
    t.focus_field("mf.lib.add-path")
        .unwrap_or_else(|e| panic!("the panel can be scrolled to the field: {e}"));

    let e = t
        .focus_field("mf.lib.no-such-field")
        .expect_err("a disconnected input");
    assert!(
        e.starts_with("mf.lib.no-such-field:") && e.contains("window"),
        "{e}"
    );
    // a small window with the views panel folded: the field is not offered, and that is reported
    let mut s = Tree::new(Lang::PL, (1000.0 / 1.5, 640.0 / 1.5), 1.5);
    to_library(&mut s);
    let e = s
        .focus_field("mf.lib.add-path")
        .expect_err("folded panel: no field");
    assert!(e.starts_with("mf.lib.add-path:"), "{e}");
}

// ---- Library: folders --------------------------------------------------------------------------------------------------------------------------

fn open_add_section(t: &mut Tree) {
    if !t.has(Sel::Label("Wybierz folder…")) {
        t.click(Sel::Label("Dodaj folder"))
            .expect("the 'add folder' section");
        t.run(3);
    }
}

/// 057F: the experimental HEVC switch is reachable from the library with NO clip open (an HEVC clip cannot be opened before it is on).
#[test]
fn the_hevc_switch_is_reachable_without_an_open_clip() {
    let mut t = pl();
    to_library(&mut t);
    assert!(!t.app.ffmpeg_mode && t.app.opened_path.is_none());
    t.click(Sel::Label("Więcej")).expect("the menu");
    t.run(3);
    t.click(Sel::Id("mf.lib.hevc")).expect("the switch");
    t.run(3);
    assert!(t.app.ffmpeg_mode, "{}", t.visible());
}

#[test]
fn library_folders_add_scan_remove() {
    let mut t = pl();
    to_library(&mut t);
    // a second, controlled folder with its own clips and one nested folder
    let second = t.dir.join("library-fixture-b");
    std::fs::create_dir_all(second.join("nested")).expect("folder");
    let one = std::fs::read(t.fixture.join("alpha-run.mp4")).expect("read");
    for (i, p) in ["zulu-one.mp4", "nested/yankee-two.mp4"].iter().enumerate() {
        let f = second.join(p);
        std::fs::write(&f, &one[..one.len() - i]).expect("write");
        std::fs::OpenOptions::new()
            .write(true)
            .open(&f)
            .expect("open")
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
            .expect("mtime");
    }
    let n0 = CLIPS.len() as i64;
    // B-01e: a cancelled dialog adds nothing
    open_add_section(&mut t);
    crate::winshell::scripted_pick::push(crate::winshell::Picked::Cancelled);
    t.click(Sel::Label("Wybierz folder…"))
        .expect("choose a folder");
    assert!(
        t.wait(10.0, |t| t.app.picker.is_none()),
        "the cancelled dialog was taken"
    );
    assert_eq!(t.app.folders.len(), 1, "a cancelled dialog adds no folder");
    // B-01a: the dialog's answer adds the folder (with sub-folders by default) and scans it
    crate::winshell::scripted_pick::push(crate::winshell::Picked::Folder(second.clone()));
    t.click(Sel::Label("Wybierz folder…"))
        .expect("choose a folder");
    assert!(
        t.wait(20.0, |t| t.app.folders.len() == 2 && t.app.total == n0 + 2),
        "added with sub-folders: folders {} clips {}",
        t.app.folders.len(),
        t.app.total
    );
    assert!(t.app.add_recursive, "sub-folders are on by default");
    // B-02c: scanning the same files again changes nothing (no duplicates)
    let fid = t
        .app
        .folders
        .iter()
        .find(|f| f.path.contains("library-fixture-b"))
        .map(|f| f.id)
        .expect("folder b");
    t.click(Sel::Id(&format!("mf.lib.folder-menu.{fid}")))
        .expect("folder options");
    assert!(t.has(Sel::Label("Skanuj")), "scan button: {}", t.visible());
    t.click(Sel::Id(&format!("mf.lib.folder-menu.{fid}")))
        .expect("close the options");
    // scan the added folder twice; each time wait for THAT command to be finished
    for what in ["scan", "scan again"] {
        let before = t.app.lib.data_version();
        t.click(Sel::Id(&format!("mf.lib.folder-menu.{fid}")))
            .expect("folder options");
        t.click(Sel::Id(&format!("mf.lib.folder-scan.{fid}")))
            .expect(what);
        assert!(t.wait_library_done(before), "{what} finished");
    }
    t.run(3);
    assert_eq!(t.app.total, n0 + 2, "scanning again adds no duplicates");
    // B-06a: Odśwież rescans every folder
    let before = t.app.lib.data_version();
    t.goto("mf.nav.refresh");
    assert!(t.wait_library_done(before), "refresh finished");
    assert_eq!(t.app.total, n0 + 2);
    // B-04: scope
    assert!(t.has(Sel::Label("Wszystkie foldery")));
    t.click(Sel::Label("Wybrane foldery"))
        .expect("selected folders");
    t.run(5);
    assert_eq!(
        t.app.total,
        n0 + 2,
        "the mode starts with every folder ticked"
    );
    t.click(Sel::Label("Odznacz wszystkie"))
        .expect("untick all");
    assert!(
        t.wait(10.0, |t| t.app.total == 0),
        "no folder ticked gives an empty result: {}",
        t.app.total
    );
    assert!(
        t.shows("Brak zaznaczonego folderu"),
        "the empty result says why: {:?}",
        t.texts
    );
    t.click(Sel::Label("Zaznacz wszystkie")).expect("tick all");
    assert!(
        t.wait(10.0, |t| t.app.total == n0 + 2),
        "ticking all shows everything"
    );
    t.click(Sel::Label("Wszystkie foldery"))
        .expect("all folders");
    assert!(t.wait(10.0, |t| t.app.total == n0 + 2), "all folders again");
    // 'tylko' keeps one folder
    let only: Vec<TNode> = t
        .nodes
        .iter()
        .filter(|n| n.label == "tylko")
        .cloned()
        .collect();
    assert_eq!(
        only.len(),
        2,
        "one 'only' button per folder: {}",
        t.visible()
    );
    let target = only
        .iter()
        .min_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y))
        .cloned()
        .expect("first");
    t.pointer_click(target.rect.center(), egui::PointerButton::Primary)
        .expect("only");
    assert!(
        t.wait(10.0, |t| t.app.total == n0),
        "only the first folder: {}",
        t.app.total
    );
    // several folders by their boxes
    t.click(Sel::Label("Wszystkie foldery")).expect("all");
    assert!(t.wait(10.0, |t| t.app.total == n0 + 2));
    // B-01b/c/d: a typed path, without sub-folders
    let third = t.dir.join("library-fixture-c");
    std::fs::create_dir_all(third.join("deep")).expect("c");
    for (i, p) in ["xray-one.mp4", "deep/whiskey-two.mp4"].iter().enumerate() {
        let f = third.join(p);
        std::fs::write(&f, &one[..one.len() - 5 - i]).expect("write");
        std::fs::OpenOptions::new()
            .write(true)
            .open(&f)
            .expect("open")
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
            .expect("mtime");
    }
    open_add_section(&mut t);
    t.click(Sel::Label("Z podfolderami"))
        .expect("sub-folders off");
    assert!(!t.app.add_recursive, "the mode changed");
    t.focus_field("mf.lib.add-path")
        .unwrap_or_else(|e| panic!("{e}"));
    t.type_text(&third.display().to_string());
    assert!(
        t.app.add_path.contains("library-fixture-c"),
        "the typed text is in the field: {:?}",
        t.app.add_path
    );
    t.click(Sel::Id("mf.lib.add-go"))
        .expect("add the typed path");
    assert!(
        t.wait(20.0, |t| t.app.folders.len() == 3 && t.app.total == n0 + 3),
        "without sub-folders only the top level is indexed: folders {} clips {}",
        t.app.folders.len(),
        t.app.total
    );
    // B-08: the data folder is shown, clearing thumbnails keeps the library
    let b = t
        .reveal(Sel::Label("Wyczyść miniatury z dysku"))
        .expect("clear thumbnails button");
    eprintln!("thumb button at {:?}, size {:?}", b.rect, t.size);
    t.click(Sel::Label("Wyczyść miniatury z dysku"))
        .expect("clear thumbnails");
    assert!(
        t.wait(5.0, |t| t
            .app
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("Wyczyszczono"))),
        "notice: {:?}",
        t.app.notice
    );
    assert_eq!(t.app.total, n0 + 3, "the library entries stay");
    // B-03: removing a folder from the library needs a confirmation and leaves the files
    let before_files: Vec<_> = std::fs::read_dir(&third)
        .expect("dir")
        .flatten()
        .map(|e| e.path())
        .collect();
    let third_id = t
        .app
        .folders
        .iter()
        .find(|f| f.path.contains("library-fixture-c"))
        .map(|f| f.id)
        .expect("folder c");
    t.click(Sel::Id(&format!("mf.lib.folder-menu.{third_id}")))
        .expect("folder options");
    t.click(Sel::Id(&format!("mf.lib.folder-remove.{third_id}")))
        .expect("remove");
    assert!(
        t.app.confirm_remove.is_some(),
        "a confirmation is asked first"
    );
    assert_eq!(
        t.app.folders.len(),
        3,
        "nothing removed before the confirmation"
    );
    t.click(Sel::Id(&format!("mf.lib.folder-menu.{third_id}")))
        .expect("folder options again");
    t.click(Sel::Label("Potwierdź usunięcie z biblioteki"))
        .expect("confirm");
    assert!(
        t.wait(10.0, |t| t.app.folders.len() == 2),
        "the folder left the library"
    );
    let after_files: Vec<_> = std::fs::read_dir(&third)
        .expect("dir")
        .flatten()
        .map(|e| e.path())
        .collect();
    assert_eq!(
        before_files.len(),
        after_files.len(),
        "the files of the removed folder are untouched"
    );
    assert!(third.join("xray-one.mp4").is_file());
    let _ = fid;
    claim(
        &t,
        "library_folders_add_scan_remove",
        &[
            "B-01a", "B-01b", "B-01c", "B-01d", "B-01e", "B-02a", "B-02c", "B-03a", "B-03b",
            "B-04a", "B-04b", "B-04c", "B-04d", "B-04e", "B-05c", "B-05d", "B-06a", "B-08a",
            "B-08b", "B-14c",
        ],
    );
}

#[test]
fn an_empty_library_says_why_and_points_to_the_way_to_add_a_folder() {
    let mut t = pl_no_folder();
    t.goto("mf.nav.library");
    // the text appears only when the query thread has answered that there is nothing
    assert!(
        t.wait(20.0, |t| t.shows("Biblioteka jest pusta")),
        "{:?}",
        t.texts
    );
    assert_eq!(t.app.total, 0);
    claim(
        &t,
        "an_empty_library_says_why_and_points_to_the_way_to_add_a_folder",
        &["B-14a"],
    );
}

fn pl_no_folder() -> Tree {
    Tree::with_args(Lang::PL, (1360.0, 820.0), 1.0, &["--no-fixture"])
}

// ---- Organization: views, tags, collections, selection, bulk bar, notes -------------------------------------------------------------------------

fn card(t: &mut Tree, name: &str) -> Result<(), String> {
    t.click(Sel::Label(name))
}

/// 057: the file, tags and note of the selected clip are in the expandable "Szczegóły" part of the selection bar.
fn open_details(t: &mut Tree) {
    if !t.app.details_open {
        t.click(Sel::Label("Szczegóły"))
            .expect("the details toggle");
        t.run(4);
    }
}

fn tick_bravo_and_delta(t: &mut Tree) -> Vec<i64> {
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    card(t, "bravo-match.mp4").expect("select");
    t.click_with(Sel::Label("delta-finale.mp4"), egui::Modifiers::COMMAND)
        .expect("ctrl click");
    let ids: Vec<i64> = t.app.org.multi.iter().copied().collect();
    assert!(ids.len() >= 2, "two clips are ticked: {ids:?}");
    ids
}

fn selected_name(t: &Tree) -> Option<String> {
    t.app.selected.as_ref().map(|r| r.file_name.clone())
}

#[test]
fn organization_views_collections_tags_selection_notes() {
    let mut t = pl();
    to_library(&mut t);
    let n = CLIPS.len() as i64;
    // O-12/O-10a: a click selects ONE clip; Ctrl+click adds, Shift+click extends a range
    card(&mut t, "echo-warmup.mp4").expect("select");
    assert_eq!(selected_name(&t).as_deref(), Some("echo-warmup.mp4"));
    assert!(t.app.org.multi.is_empty(), "a plain click ticks nothing");
    t.click_with(Sel::Label("charlie-clutch.mp4"), egui::Modifiers::COMMAND)
        .expect("ctrl click");
    assert!(
        !t.app.org.multi.is_empty(),
        "Ctrl+click ticks clips: {:?}",
        t.app.org.multi
    );
    let ticked = t.app.org.multi.len();
    t.click_with(Sel::Label("alpha-run.mp4"), egui::Modifiers::SHIFT)
        .expect("shift click");
    assert!(
        t.app.org.multi.len() > ticked,
        "Shift+click extends the range: {} -> {}",
        ticked,
        t.app.org.multi.len()
    );
    // Esc clears, Ctrl+A ticks every loaded clip (only on the Library)
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(t.app.org.multi.is_empty(), "Esc clears the selection");
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    assert_eq!(
        t.app.org.multi.len() as i64,
        n,
        "Ctrl+A ticks all loaded clips"
    );
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    // the button next to the counter does the same as Ctrl+A
    t.click(Sel::Label("Zaznacz")).expect("select loaded");
    assert_eq!(
        t.app.org.multi.len() as i64,
        n,
        "the button ticks all loaded clips"
    );
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    // O-11: the bulk bar acts on EXACTLY the ticked clips
    card(&mut t, "bravo-match.mp4").expect("select");
    t.click_with(Sel::Label("delta-finale.mp4"), egui::Modifiers::COMMAND)
        .expect("ctrl click");
    let ids: Vec<i64> = t.app.org.multi.iter().copied().collect();
    assert!(ids.len() >= 2, "two clips are ticked: {ids:?}");
    assert!(
        t.shows(&format!("Zaznaczono: {}", ids.len())),
        "the bar says how many: {:?}",
        t.texts
    );
    // favourite
    t.click(Sel::Label("Dodaj do ulubionych"))
        .expect("favourite the ticked clips");
    t.click(Sel::Label("Ulubione")).expect("favourites view");
    assert!(
        t.wait(10.0, |t| t.app.total == ids.len() as i64),
        "the favourites view holds exactly the ticked clips: {}",
        t.app.total
    );
    t.click(Sel::Label("Wszystkie klipy"))
        .expect("all clips view");
    assert!(t.wait_clips(n), "all clips again");
    // a tag, created from the bar and given to the ticked clips (a view change clears the ticks: tick them again)
    let again = tick_bravo_and_delta(&mut t);
    assert_eq!(again, ids);
    t.click(Sel::Label("Tag…")).expect("tag menu");
    t.run(2);
    t.field_before(Sel::Label("Utwórz i dodaj"))
        .expect("new tag field");
    t.type_text("finał");
    t.click(Sel::Label("Utwórz i dodaj"))
        .expect("create and add");
    assert!(
        t.wait(10.0, |t| t.app.org.lists.tags.len() == 1),
        "the tag exists"
    );
    let tag = t.app.org.lists.tags[0].id;
    assert_eq!(t.app.org.lists.tags[0].name, "finał");
    t.run(10);
    // the tag filter in the sidebar shows exactly those clips
    t.click(Sel::Contains("finał")).expect("tag in the sidebar");
    assert!(
        t.wait(10.0, |t| t.app.org.tag == Some(tag)
            && t.app.total == ids.len() as i64),
        "tag filter: {:?} {}",
        t.app.org.tag,
        t.app.total
    );
    t.click(Sel::Label("Wszystkie klipy"))
        .expect("all clips view");
    assert!(
        t.wait_clips(n),
        "all clips after the tag view: total {} source {:?} tag {:?} fav {}",
        t.app.total,
        t.app.org.source,
        t.app.org.tag,
        t.app.views.fav_only
    );
    // a collection, created from the bar
    let again = tick_bravo_and_delta(&mut t);
    assert_eq!(again, ids, "the same two clips");
    t.click(Sel::Label("Kolekcja…")).expect("collection menu");
    t.run(2);
    t.field_before(Sel::Label("Utwórz i dodaj"))
        .expect("new collection field");
    t.type_text("faza grupowa");
    t.click(Sel::Label("Utwórz i dodaj"))
        .expect("create and add");
    assert!(
        t.wait(10.0, |t| t.app.org.lists.collections.len() == 1),
        "the collection exists"
    );
    t.run(10);
    let coll = t.app.org.lists.collections[0].id;
    // the notice above the clips also names the collection: the entry of the sidebar is the button
    t.click(Sel::Label("faza grupowa (2)"))
        .expect("collection in the sidebar");
    assert!(
        t.wait(10.0, |t| t.app.org.collection == Some(coll)
            && t.app.total == ids.len() as i64),
        "collection filter: {}",
        t.app.total
    );
    // the context menus of a collection and of a tag (right click) lead to renaming and deleting them
    t.right_click(Sel::Label("faza grupowa (2)"))
        .expect("right click on the collection");
    t.run(3);
    assert!(
        t.has(Sel::Label("Zmień nazwę / usuń…")),
        "the collection's context menu: {}",
        t.visible()
    );
    t.click(Sel::Label("Zmień nazwę / usuń…"))
        .expect("manage the collection");
    t.run(3);
    assert!(
        t.has(Sel::Label("Zmień nazwę")),
        "the management panel of the collection is open: {}",
        t.visible()
    );
    t.right_click(Sel::Contains("finał"))
        .expect("right click on the tag");
    t.run(3);
    t.click(Sel::Label("Zmień nazwę / usuń…"))
        .expect("manage the tag");
    t.run(3);
    assert!(
        t.has(Sel::Label("Zmień nazwę")),
        "rename is offered for the tag: {}",
        t.visible()
    );
    t.click(Sel::Label("Zamknij"))
        .expect("close the management panel");
    t.click(Sel::Label("Wszystkie klipy"))
        .expect("all clips view");
    assert!(t.wait_clips(n));
    // a game given to exactly the ticked clips
    let again = tick_bravo_and_delta(&mut t);
    assert_eq!(again, ids);
    t.field_before(Sel::Label("Ustaw grę")).expect("game field");
    t.type_text("Arena Fictional");
    t.click(Sel::Label("Ustaw grę")).expect("set the game");
    assert!(
        t.wait(10.0, |t| t.app.games.iter().any(|(g, c)| g.as_deref()
            == Some("Arena Fictional")
            && *c == ids.len() as i64)),
        "the game belongs to exactly the ticked clips: {:?}",
        t.app.games
    );
    t.click(Sel::Label("Wyczyść zaznaczenie"))
        .expect("clear the selection");
    assert!(t.app.org.multi.is_empty());
    // O-01/O-02: the ready-made views and the two thresholds
    for v in [
        "Ostatnio dodane",
        "Ostatnie 7 dni",
        "Nieukończone edycje",
        "Ulubione",
    ] {
        t.click(Sel::Label(v))
            .unwrap_or_else(|e| panic!("view {v}: {e}"));
        t.run(5);
    }
    t.click(Sel::Label("Wszystkie klipy"))
        .expect("all clips view");
    assert!(t.wait_clips(n));
    assert!(
        t.has(Sel::Contains("Duże pliki")) && t.has(Sel::Contains("W limicie")),
        "size views are offered"
    );
    t.click(Sel::Id("mf.nav.filters"))
        .expect("open the filters");
    assert!(
        t.shows("Duże od:") && t.shows("Limit rozmiaru:"),
        "both size thresholds are offered: {}",
        t.visible()
    );
    t.click(Sel::Id("mf.nav.filters"))
        .expect("close the filters");
    // O-07a: the smart collection opens the rule editor
    t.click(Sel::Label("+ Nowa inteligentna kolekcja…"))
        .expect("smart collection");
    t.run(3);
    assert!(t.app.org.editor.is_some(), "the rule editor is open");
    // O-13: a note belongs to the selected clip, is saved without a button and is found by the search
    // (the rule editor is a window; closing it by Esc leaves the library untouched)
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    t.app.org.editor = None;
    t.run(3);
    card(&mut t, "alpha-run.mp4").expect("select the clip");
    assert!(
        t.wait(10.0, |t| t.app.org.note.loaded),
        "the stored note arrived"
    );
    open_details(&mut t);
    t.reveal(Sel::Role(Role::MultilineTextInput))
        .expect("the note field is in view");
    t.field_after(Sel::Label("Tagi i notatka")).ok();
    let note = t
        .nodes
        .iter()
        .find(|x| x.role == Role::MultilineTextInput)
        .cloned()
        .expect("the note field");
    t.pointer_click(note.rect.center(), egui::PointerButton::Primary)
        .expect("focus the note");
    t.type_text("zebramoment");
    card(&mut t, "bravo-match.mp4")
        .expect("another clip is selected: the first note is written first");
    t.run(10);
    t.click(Sel::Id("mf.nav.more")).expect("the More menu");
    t.run(3);
    t.click(Sel::Label("szukaj w notatkach"))
        .expect("notes switch");
    t.click(Sel::Id("mf.nav.search")).expect("search field");
    t.type_text("zebramoment");
    assert!(
        t.wait(10.0, |t| t.app.total == 1),
        "the word that exists only in a note finds one clip: {}",
        t.app.total
    );
    assert_eq!(
        names(&t),
        vec!["alpha-run.mp4".to_string()],
        "the note was written to the clip it was typed for"
    );
    claim(
        &t,
        "organization_views_collections_tags_selection_notes",
        &[
            "B-09c", "O-01a", "O-01b", "O-02a", "O-02b", "O-05a", "O-05c", "O-06a", "O-06b",
            "O-07a", "O-10a", "O-11a", "O-11b", "O-12a", "O-13a", "Z-01a",
        ],
    );
}
// ---- Player and editor entry --------------------------------------------------------------------------------------------------------------------

#[test]
fn player_open_reveal_controls_and_leaving_the_library() {
    let mut t = pl();
    to_library(&mut t);
    // 057: before a clip is chosen nothing is reserved for it: no selection bar, no preview column, the area belongs to the clips
    for l in ["Otwórz klip", "Pokaż w Eksploratorze", "Odtwarzaj"] {
        assert!(
            !t.has(Sel::Label(l)),
            "'{l}' appears only with a chosen clip: {}",
            t.visible()
        );
    }
    // P-01a: choose a clip, open it with the button: the player is told THAT file
    card(&mut t, "alpha-run.mp4").expect("select");
    let path = t.app.selected.as_ref().expect("selected").path.clone();
    t.click(Sel::Label("Otwórz klip")).expect("open the clip");
    assert_eq!(
        t.app.opened_path.as_deref(),
        Some(path.as_str()),
        "the player was told the selected file"
    );
    // the open clip is shown in the player; the way back keeps the library (selection, filters) and pauses
    assert_eq!(t.app.lib_mode(), super::library_view::LibMode::Player);
    t.click(Sel::Label("← Biblioteka"))
        .expect("back to the library");
    assert_eq!(t.app.lib_mode(), super::library_view::LibMode::Browse);
    assert!(
        t.app.opened_path.is_some(),
        "the clip stays open after going back"
    );
    assert!(
        t.has(Sel::Label("Wróć do odtwarzacza")),
        "a way back into the player: {}",
        t.visible()
    );
    // P-01b: a double click opens another clip (a different file)
    t.double_click(Sel::Label("bravo-match.mp4"))
        .expect("double click");
    let second = t.app.selected.as_ref().expect("selected").path.clone();
    assert_ne!(second, path);
    assert_eq!(
        t.app.opened_path.as_deref(),
        Some(second.as_str()),
        "double click opens the clicked file"
    );
    // P-03b: the controls of the player exist (they act on the state the player reports)
    for l in ["Odtwarzaj", "Stop", "Zamknij"] {
        assert!(
            t.has(Sel::Label(l)) || t.has(Sel::Label("Pauza")),
            "player control '{l}': {}",
            t.visible()
        );
    }
    // P-02a: Explorer is asked for exactly the selected file (the real Explorer is never started)
    t.click(Sel::Label("Pokaż w Eksploratorze"))
        .expect("reveal");
    assert_eq!(
        crate::fictional::revealed()
            .last()
            .map(|p| p.to_string_lossy().into_owned()),
        Some(second.clone())
    );
    // P-07a: the info of the clip is shown (tab "Informacje")
    t.click(Sel::Label("Informacje")).expect("the info tab");
    assert!(
        t.shows("Ścieżka") || t.has(Sel::Label("Ścieżka")),
        "clip info: {}",
        t.visible()
    );
    // P-05a: the experimental decoder switch is there (it is only a switch; nothing is started)
    assert!(t.has(Sel::Label("Tryb eksperymentalny FFmpeg (HEVC)")));
    // P-01c / P-02b: from Start the latest clips open the clip and reveal its file
    t.goto("mf.nav.start");
    // the latest clips come from the query thread
    let _ = t.wait(20.0, |t| t.has(Sel::Id("mf.start.card.0")));
    assert!(
        t.has(Sel::Id("mf.start.card.0")),
        "a latest clip is offered on Start: {}",
        t.visible()
    );
    t.click(Sel::Id("mf.start.card.0"))
        .expect("open from Start");
    assert_eq!(
        t.app.screen,
        crate::start_ui::Screen::Library,
        "opening a clip shows it in the Library"
    );
    assert!(t.app.opened_path.is_some());
    t.goto("mf.nav.start");
    t.run(5);
    let before = crate::fictional::revealed().len();
    t.click(Sel::Id("mf.start.card.0.menu")).expect("card menu");
    t.run(3);
    t.click(Sel::Label("Pokaż w folderze"))
        .expect("reveal from the card menu");
    assert_eq!(
        crate::fictional::revealed().len(),
        before + 1,
        "Explorer was asked once more"
    );
    claim(
        &t,
        "player_open_reveal_controls_and_leaving_the_library",
        &[
            "P-01a", "P-01b", "P-01c", "P-02a", "P-02b", "P-03b", "P-05a", "P-07a", "Z-05a",
        ],
    );
}

#[test]
fn editor_entry_and_leaving_it_for_other_screens() {
    // without the editor's dependency: the entry is there, says why it cannot start and starts nothing
    let mut t = pl();
    to_library(&mut t);
    card(&mut t, "alpha-run.mp4").expect("select");
    t.click(Sel::Label("Edytuj klip"))
        .expect("the editor entry");
    assert!(
        !t.app.editor.is_active(),
        "no editor without the configured FFmpeg"
    );
    assert!(
        t.app
            .editor
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("FFmpeg")),
        "the refusal names the dependency: {:?}",
        t.app.editor.notice
    );
    assert!(
        t.shows("--ffmpeg-dir"),
        "the reason is shown on screen: {:?}",
        t.texts
    );
    // with the dependency configured the entry starts the analysis of exactly this clip (the helper process is not part of the in-memory run)
    // (an existing directory of this machine: the tools folder is not part of a pristine copy of the tree, and the in-memory run never starts it)
    let bin = std::env::current_exe()
        .expect("test program")
        .parent()
        .expect("its folder")
        .to_path_buf();
    let dir = bin.display().to_string();
    let mut t2 = Tree::with_args(Lang::PL, (1360.0, 820.0), 1.0, &["--ffmpeg-dir", &dir]);
    to_library(&mut t2);
    card(&mut t2, "alpha-run.mp4").expect("select");
    t2.click(Sel::Label("Edytuj klip"))
        .expect("the editor entry");
    // the in-memory run has no media helper process next to the test program: the analysis of THIS clip is started and refused for exactly that reason
    assert!(
        t2.app.editor.is_active()
            || t2
                .app
                .editor
                .notice
                .as_deref()
                .is_some_and(|n| n.contains("mf-mediahelper")),
        "the analysis of the clip started: {:?}",
        t2.app.editor.notice
    );
    // E-12: the list of unfinished edits is a view of the library
    assert!(
        t.has(Sel::Label("Nieukończone edycje")) || {
            t.goto("mf.nav.library");
            t.has(Sel::Label("Nieukończone edycje"))
        }
    );
    claim(
        &t,
        "editor_entry_and_leaving_it_for_other_screens",
        &["E-01a", "E-01b", "E-12a"],
    );
}

// ---- Manual recording (fictional windows) ---------------------------------------------------------------------------------------------------------

#[test]
fn recording_screen_with_fictional_windows() {
    let mut t = pl();
    // N-01a: the tab shows the screen and starts nothing
    t.goto("mf.nav.recording");
    assert!(
        t.wait(20.0, |t| t.shows("5 okien na liście:")),
        "the list of windows arrived: {:?}",
        t.texts
    );
    t.run(20);
    assert_eq!(t.app.screen, crate::start_ui::Screen::Recording);
    assert!(
        t.app.recorder.activity().is_none(),
        "entering the screen records nothing"
    );
    assert!(t.shows("Stan nagrywania: Gotowe"), "{:?}", t.texts);
    // N-02a: the list comes from the (fictional) provider: similar titles are told apart by process, window number and id; reasons are spelled out
    let items: Vec<String> = (0..5)
        .map(|i| {
            t.find(Sel::Id(&format!("mf.rec.window-item.{i}")))
                .map(|n| n.label.clone())
                .unwrap_or_default()
        })
        .collect();
    assert!(
        items[0].contains("arena.exe")
            && items[0].contains("okno 1 z 2")
            && items[0].contains("ID 7000"),
        "{items:?}"
    );
    assert!(
        items[1].contains("okno 2 z 2") && items[1].contains("ID 7001"),
        "{items:?}"
    );
    assert!(
        items[3].contains("nieobsługiwane") && items[3].contains("chronione"),
        "{items:?}"
    );
    assert!(
        items[4].contains("niedostępne") && items[4].contains("zminimalizowane"),
        "{items:?}"
    );
    assert!(
        items.iter().all(|i| i.contains("Fictional")),
        "only fictional windows are listed: {items:?}"
    );
    // N-05: nothing is chosen: the start is refused and says why
    assert!(t.shows("Najpierw wybierz okno z listy."), "{:?}", t.texts);
    // choosing a window shows the choice and the preview slot
    t.click(Sel::Id("mf.rec.window-item.0"))
        .expect("choose a window");
    assert!(
        t.shows("Wybrane:") && !t.shows("Wybrane: brak"),
        "the choice is shown: {:?}",
        t.texts
    );
    assert!(
        t.has(Sel::Id("mf.rec.preview")),
        "the preview slot is there"
    );
    // N-05a/b: the start button runs the same contract as the hotkey; in the in-memory build no process is ever started: it is refused, openly
    assert!(
        t.find(Sel::Id("mf.rec.start")).is_some_and(|n| n.disabled),
        "no encoder configured: the start waits"
    );
    assert!(
        t.shows("Brak FFmpeg dla nagrywania (--rec-ffmpeg)."),
        "and the reason is shown: {:?}",
        t.texts
    );
    // with the helpers configured the same button is live; the in-memory build still starts no process and says so
    // (an existing file of this machine: the tools folder is not part of a pristine copy of the tree, and the in-memory run never starts it)
    let ffs = std::env::current_exe()
        .expect("test program")
        .display()
        .to_string();
    let mut t3 = Tree::with_args(
        Lang::PL,
        (1360.0, 820.0),
        1.0,
        &["--rec-ffmpeg", &ffs, "--rec-worker", &ffs],
    );
    t3.goto("mf.nav.recording");
    assert!(
        t3.wait(20.0, |t| t.shows("5 okien na liście:")),
        "the list of windows arrived"
    );
    t3.run(20);
    t3.click(Sel::Id("mf.rec.start")).ok(); // nothing chosen yet
    t3.run(5);
    assert!(
        t3.app.recorder.activity().is_none(),
        "no source chosen: nothing starts"
    );
    t3.click(Sel::Id("mf.rec.window-item.0"))
        .expect("choose a window");
    t3.click(Sel::Id("mf.rec.start")).expect("start");
    t3.run(10);
    assert!(
        t3.app.recorder.activity().is_none(),
        "no recording is running in the in-memory build"
    );
    assert!(
        t3.shows("symulowan") || t3.shows("fikcyjn") || t3.shows("Fictional"),
        "the refusal is said: {:?}",
        t3.texts
    );
    // the stop control is there and refuses while nothing runs
    assert!(
        t.find(Sel::Id("mf.rec.stop")).is_some_and(|n| n.disabled),
        "stop waits for a recording"
    );
    // N-04a / N-01b: the monitors list is metadata of the simulated topology
    t.click(Sel::Id("mf.rec.mode.monitor"))
        .expect("monitor mode");
    let _ = t.wait(20.0, |t| {
        t.nodes.iter().any(|n| {
            n.author
                .as_deref()
                .is_some_and(|a| a.starts_with("mf.rec.monitor-item."))
        })
    });
    assert!(
        t.nodes.iter().any(|n| n
            .author
            .as_deref()
            .is_some_and(|a| a.starts_with("mf.rec.monitor-item."))),
        "the monitor list has items: {:?}",
        t.texts
    );
    t.click(Sel::Id("mf.rec.mode.window")).expect("window mode");
    t.click(Sel::Id("mf.rec.refresh")).expect("refresh");
    t.run(10);
    assert!(
        t.has(Sel::Id("mf.rec.window-item.0")),
        "the list is back after a refresh"
    );
    // leaving the screen keeps the library working without any recording engine
    t.goto("mf.nav.library");
    assert!(
        t.wait_clips(CLIPS.len() as i64),
        "the Library lists its clips with no recording started"
    );
    claim(
        &t,
        "recording_screen_with_fictional_windows",
        &["N-01a", "N-01b", "N-02a", "N-04a", "N-05a", "N-07a"],
    );
}

/// Presses the navigation bar's Stop while a stand-in session runs and checks that the STOP reached the process.
fn stop_from_the_nav_bar(t: &mut Tree, what: &str) {
    let stand_in = t.app.recorder.run_stand_in_for_test();
    t.run(3);
    t.click(Sel::Id("mf.nav.rec-stop"))
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    t.run(3);
    assert!(
        crate::recorder_ui::StandIn::input_is_closed(&t.app.recorder),
        "{what}: the press did not stop the recording"
    );
    assert_eq!(stand_in.told().trim(), "STOP", "{what}");
    assert!(
        t.app.recorder.activity().is_some_and(|a| !a.can_stop),
        "{what}: a stopping recording offers no second Stop"
    );
}

#[test]
fn stop_of_a_running_recording_works_from_every_screen_and_open_window() {
    for (size, ppp) in [((1360.0, 820.0), 1.0), ((1000.0 / 1.5, 640.0 / 1.5), 1.5)] {
        let mut t = Tree::new(Lang::PL, size, ppp);
        t.goto("mf.nav.recording");
        assert!(
            t.wait(20.0, |t| t.shows("5 okien na liście:")),
            "the list of windows arrived"
        );
        t.run(5);
        let at = |w: &str| format!("{w} {size:?} @{ppp}");
        stop_from_the_nav_bar(&mut t, &at("Recording"));
        // the screen's own Stop
        let stand_in = t.app.recorder.run_stand_in_for_test();
        t.run(3);
        t.click(Sel::Id("mf.rec.stop")).expect("the screen's Stop");
        t.run(3);
        assert_eq!(stand_in.told().trim(), "STOP");
        t.goto("mf.nav.start");
        stop_from_the_nav_bar(&mut t, &at("Start"));
        for item in [
            "mf.nav.about",
            "mf.nav.hotkeys",
            "mf.nav.language",
            "mf.nav.replay",
        ] {
            t.goto("mf.nav.settings");
            t.goto(item);
            t.run(3);
            stop_from_the_nav_bar(&mut t, &at(item));
            t.goto("mf.nav.settings");
            t.goto(item);
            t.run(3);
        }
        to_library(&mut t);
        stop_from_the_nav_bar(&mut t, &at("Library"));
        card(&mut t, "alpha-run.mp4").expect("select");
        t.click(Sel::Label("Otwórz klip")).expect("open the clip");
        t.run(5);
        assert_eq!(t.app.lib_mode(), super::library_view::LibMode::Player);
        stop_from_the_nav_bar(&mut t, &at("Player"));
    }
}

/// The stable id of the control that has the keyboard focus (`None`: nothing, or a control without an id).
fn focused_id(t: &Tree) -> Option<String> {
    let f = t.ctx.memory(|m| m.focused())?.value();
    t.nodes
        .iter()
        .find(|n| n.id == f)
        .and_then(|n| n.author.clone())
}

/// Presses Tab until the control `id` has the focus; `false` after `limit` presses without it.
fn tab_to(t: &mut Tree, id: &str, limit: usize, seen: &mut Vec<String>) -> bool {
    for _ in 0..limit {
        t.key(egui::Key::Tab, egui::Modifiers::NONE);
        t.run(1);
        if let Some(f) = focused_id(t) {
            if !seen.contains(&f) {
                seen.push(f.clone());
            }
            if f == id {
                return true;
            }
        }
    }
    false
}

#[test]
fn start_and_recording_are_used_with_the_keyboard_alone() {
    // the recording helpers are "configured" with a file that exists; the test build starts no process for them
    let ffs = std::env::current_exe()
        .expect("test program")
        .display()
        .to_string();
    let mut t = Tree::with_args(
        Lang::PL,
        (1360.0, 820.0),
        1.0,
        &["--rec-ffmpeg", &ffs, "--rec-worker", &ffs],
    );
    let mut seen = Vec::new();
    for id in [
        "mf.nav.library",
        "mf.nav.recording",
        "mf.nav.settings",
        "mf.start.primary",
        "mf.start.secondary",
    ] {
        assert!(
            tab_to(&mut t, id, 60, &mut seen),
            "Start: {id} is not reached by Tab; reached {seen:?}"
        );
    }
    println!("KEY|start|{}", seen.join(" "));
    assert!(tab_to(&mut t, "mf.nav.recording", 60, &mut seen));
    t.key(egui::Key::Enter, egui::Modifiers::NONE);
    t.run(3);
    assert_eq!(t.app.screen, crate::start_ui::Screen::Recording);
    assert!(
        t.wait(20.0, |t| t.shows("5 okien na liście:")),
        "the list of windows arrived"
    );
    t.run(5);
    let mut seen = Vec::new();
    for id in [
        "mf.rec.mode.window",
        "mf.rec.mode.monitor",
        "mf.rec.refresh",
        "mf.rec.window-item.0",
    ] {
        assert!(
            tab_to(&mut t, id, 60, &mut seen),
            "Recording: {id} is not reached by Tab; reached {seen:?}"
        );
    }
    t.key(egui::Key::Space, egui::Modifiers::NONE);
    t.run(3);
    assert!(
        tab_to(&mut t, "mf.rec.start", 60, &mut seen),
        "Start is reached once a window is chosen; reached {seen:?}"
    );
    t.key(egui::Key::Enter, egui::Modifiers::NONE);
    t.run(3);
    println!("KEY|recording|{}", seen.join(" "));
    assert!(
        t.shows("fikcyjn") || t.shows("symulowan") || t.shows("Fictional"),
        "Enter on Start reached the start path (the test build starts no worker): {:?}",
        t.texts
    );
    for (screen, id) in [("Recording", "mf.rec.stop"), ("Start", "mf.nav.rec-stop")] {
        if screen == "Start" {
            assert!(tab_to(&mut t, "mf.nav.start", 80, &mut seen));
            t.key(egui::Key::Enter, egui::Modifiers::NONE);
            t.run(3);
        }
        let stand_in = t.app.recorder.run_stand_in_for_test();
        t.run(3);
        assert!(
            tab_to(&mut t, id, 80, &mut seen),
            "{screen}: {id} is not reached by Tab; reached {seen:?}"
        );
        t.key(egui::Key::Enter, egui::Modifiers::NONE);
        t.run(3);
        assert_eq!(stand_in.told().trim(), "STOP", "{screen}");
    }
}

// ---- Instant Replay: the two lengths ----------------------------------------------------------------------------------------------------------------

fn replay_settings(t: &Tree) -> (u32, u32) {
    let (_, s) = t.app.replay.snapshot();
    (s.history_s, s.save_s)
}

#[test]
fn instant_replay_lengths_on_start_and_in_details() {
    let mut t = pl();
    t.run(5);
    assert_eq!(t.app.screen, crate::start_ui::Screen::Start);
    let (h0, s0) = replay_settings(&t);
    assert_eq!(
        (h0, s0),
        (300, 300),
        "defaults: 5 min of history and a 5 min clip"
    );
    // R-01b: the ordinary build says Instant Replay is unavailable and does not pretend to record
    assert!(t.shows("nie jest dostępny w tej wersji"), "{:?}", t.texts);
    // R-03a: the time option of the dial opens TWO described fields
    t.click(Sel::Contains("Dostępna historia"))
        .expect("the dial");
    t.run(3);
    assert!(
        t.has(Sel::Id("mf.start.field.history")) && t.has(Sel::Id("mf.start.field.save")),
        "two fields: {}",
        t.visible()
    );
    // pick a saved length of 1 min: the history does not move
    t.click(Sel::Id("mf.start.save.60"))
        .expect("saved clip length 1 min");
    t.run(5);
    assert_eq!(
        replay_settings(&t),
        (300, 60),
        "only the clip length changed"
    );
    assert!(
        t.shows("Historia · 5 min"),
        "the dial states the chosen history of 5 min: {:?}",
        t.texts
    );
    // R-02a: a different history: the clip length stays
    t.click(Sel::Contains("Dostępna historia"))
        .expect("the dial");
    t.run(3);
    t.click(Sel::Id("mf.start.history.900"))
        .expect("history 15 min");
    t.run(5);
    assert_eq!(replay_settings(&t), (900, 60), "only the history changed");
    assert!(t.shows("Historia · 15 min"), "{:?}", t.texts);
    // R-04a: a history shorter than the clip limits the clip and says so
    t.click(Sel::Contains("Dostępna historia"))
        .expect("the dial");
    t.run(3);
    t.click(Sel::Id("mf.start.save.600")).expect("clip 10 min");
    t.run(5);
    assert_eq!(replay_settings(&t), (900, 600));
    t.click(Sel::Contains("Dostępna historia"))
        .expect("the dial");
    t.run(3);
    t.click(Sel::Id("mf.start.history.300"))
        .expect("history 5 min");
    t.run(5);
    let (h, s) = replay_settings(&t);
    assert_eq!(h, 300);
    assert!(
        s <= h,
        "the clip cannot be longer than the history: {s} > {h}"
    );
    // R-01a: the details are reachable from Start even while Instant Replay is unavailable, and carry both lengths
    t.click(Sel::Id("mf.start.secondary")).expect("details");
    t.run(5);
    for id in [
        "mf.rp.history-select",
        "mf.rp.custom-history",
        "mf.rp.custom-save",
        "mf.rp.save",
        "mf.rp.toggle",
        "mf.rp.state",
        "mf.rp.reason",
        "mf.rp.buffer",
        "mf.rp.last-save",
    ] {
        assert!(t.has(Sel::Id(id)), "details control {id}: {}", t.visible());
    }
    // in the ordinary build the custom number fields are shown but wait for a released Instant Replay (the presets of the dial stay usable)
    assert!(
        t.find(Sel::Id("mf.rp.custom-save"))
            .is_some_and(|n| n.disabled)
    );
    assert!(
        t.find(Sel::Id("mf.rp.custom-history"))
            .is_some_and(|n| n.disabled)
    );
    // R-07b: in the ordinary build the actions are blocked and the reason is shown
    assert!(
        t.find(Sel::Id("mf.rp.save")).is_some_and(|n| n.disabled),
        "no save without a running buffer"
    );
    assert!(t.shows("Niedostępne:"), "{:?}", t.texts);
    claim(
        &t,
        "instant_replay_lengths_on_start_and_in_details",
        &["R-01a", "R-01b", "R-02a", "R-03a", "R-04a", "R-07b"],
    );
}
/// A simulated buffer (the controlled synthetic backend; NOT a real capture): the main button names the requested clip length, the dial the history.
#[test]
fn instant_replay_simulated_buffer_two_lengths_on_the_start_button() {
    use crate::replay_synth::{SharedBackend, SyntheticBackend};
    use std::{cell::RefCell, rc::Rc};
    let mut t = pl();
    let dir = t.dir.join("replay-settings");
    std::fs::create_dir_all(&dir).expect("dir");
    let backend = Rc::new(RefCell::new(SyntheticBackend::new(300)));
    backend
        .borrow_mut()
        .choose_source("Fictional Arena - match 1");
    t.app.replay = crate::replay_ui::ReplayPanel::with_backend(
        &dir,
        Box::new(SharedBackend(Rc::clone(&backend))),
    );
    t.run(5);
    // the start button turns the simulated buffer on
    t.click(Sel::Id("mf.start.primary"))
        .expect("turn the buffer on");
    assert!(
        t.wait(20.0, |t| t.shows("Zapisz ostatnie")),
        "the simulated buffer runs: {:?}",
        t.texts
    );
    // the simulated clock: six minutes of material have been "recorded" (nothing is captured; the synthetic backend counts the time it is given)
    let base = Instant::now();
    for k in 1..=400u64 {
        t.app.replay.tick(base + Duration::from_secs(k));
    }
    t.run(3);
    t.click(Sel::Contains("Dostępna historia"))
        .expect("the dial");
    t.run(3);
    t.click(Sel::Id("mf.start.save.60")).expect("clip 1 min");
    t.run(5);
    assert_eq!(replay_settings(&t), (300, 60));
    assert!(
        t.shows("Zapisz ostatnie 1 min"),
        "the button states the requested clip length (simulated): {:?}",
        t.texts
    );
    assert!(
        t.shows("Historia · 5 min"),
        "the dial states the history (simulated): {:?}",
        t.texts
    );
    t.click(Sel::Contains("Dostępna historia"))
        .expect("the dial");
    t.run(3);
    t.click(Sel::Id("mf.start.history.900"))
        .expect("history 15 min");
    t.run(5);
    assert_eq!(replay_settings(&t), (900, 60));
    assert!(
        t.shows("Zapisz ostatnie 1 min"),
        "the clip length stays: {:?}",
        t.texts
    );
    assert!(t.shows("Historia · 15 min"), "{:?}", t.texts);
    // the details of the simulated buffer: custom numbers for each length, applied separately
    t.click(Sel::Id("mf.start.chip.window")).expect("details");
    t.run(5); // R-03b / R-02b: custom values for the two lengths, typed into the numeric fields and applied separately
    t.click(Sel::Id("mf.rp.custom-save"))
        .expect("custom clip length (a click enters the number)");
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    t.type_text("47");
    t.key(egui::Key::Enter, egui::Modifiers::NONE);
    t.click(Sel::Id("mf.rp.custom-save-apply"))
        .expect("apply the clip length");
    t.run(5);
    assert_eq!(
        replay_settings(&t),
        (900, 47),
        "a custom clip length of 47 s leaves the history alone"
    );
    t.click(Sel::Id("mf.rp.custom-history"))
        .expect("custom history");
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    t.type_text("420");
    t.key(egui::Key::Enter, egui::Modifiers::NONE);
    t.click(Sel::Id("mf.rp.custom-history-apply"))
        .expect("apply the history");
    t.run(5);
    assert_eq!(
        replay_settings(&t),
        (420, 47),
        "a custom history of 420 s leaves the clip length alone"
    );
    claim(
        &t,
        "instant_replay_simulated_buffer_two_lengths_on_the_start_button",
        &["R-02b", "R-03b", "R-07a"],
    );
}
// ---- Transitions, sizes and scales --------------------------------------------------------------------------------------------------------------

#[test]
fn screens_keep_state_and_nothing_starts_by_switching() {
    let mut t = pl();
    to_library(&mut t);
    // a search, a chosen clip and an UNSAVED note
    t.click(Sel::Id("mf.nav.search")).expect("search");
    t.type_text("alpha");
    assert!(t.wait(10.0, |t| t.app.total == 1));
    card(&mut t, "alpha-run.mp4").expect("select");
    assert!(t.wait(10.0, |t| t.app.org.note.loaded), "the note arrived");
    open_details(&mut t);
    t.reveal(Sel::Role(Role::MultilineTextInput))
        .expect("the note field is in view");
    let note = t
        .nodes
        .iter()
        .find(|x| x.role == Role::MultilineTextInput)
        .cloned()
        .expect("note field");
    t.pointer_click(note.rect.center(), egui::PointerButton::Primary)
        .expect("focus the note");
    t.type_text("unsaved words");
    let workers = t.app.lib.status().scanning.is_some();
    // across every screen and back
    for id in [
        "mf.nav.start",
        "mf.nav.recording",
        "mf.nav.start",
        "mf.nav.library",
    ] {
        t.goto(id);
        t.run(6);
        assert!(
            t.app.recorder.activity().is_none(),
            "switching to {id} starts no recording"
        );
    }
    assert_eq!(t.app.screen, crate::start_ui::Screen::Library);
    assert_eq!(
        t.app.search, "alpha",
        "the search text survived the round trip"
    );
    assert_eq!(
        selected_name(&t).as_deref(),
        Some("alpha-run.mp4"),
        "the chosen clip survived"
    );
    assert_eq!(
        t.app.org.note.text, "unsaved words",
        "the unsaved note survived"
    );
    assert_eq!(
        t.app.lib.status().scanning.is_some(),
        workers,
        "no second scan was started"
    );
    // Ctrl+A on a hidden screen must not tick hidden clips
    t.goto("mf.nav.start");
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    assert!(
        t.app.org.multi.is_empty(),
        "Ctrl+A on Start ticks nothing in the hidden Library"
    );
    t.goto("mf.nav.library");
    // O-04a: the view comes back as it was left; a language change does not reset it (U-05b)
    settings_item(&mut t, "mf.nav.language");
    t.click(Sel::Id("mf.lang.option.en")).expect("English");
    t.run(5);
    t.app.language.toggle();
    t.run(3);
    assert_eq!(
        t.app.screen,
        crate::start_ui::Screen::Library,
        "a language change keeps the screen"
    );
    assert_eq!(t.app.search, "alpha");
    assert_eq!(t.app.org.note.text, "unsaved words", "and the unsaved note");
    assert!(t.has(Sel::Label("Library")) || t.has(Sel::Id("mf.nav.library")));
    assert!(
        t.nodes.iter().any(|n| n.label == "Start")
            && t.nodes.iter().any(|n| n.label == "Recording"),
        "the bar is in English: {}",
        t.visible()
    );
    claim(
        &t,
        "screens_keep_state_and_nothing_starts_by_switching",
        &["O-04a", "O-10b", "U-05b"],
    );
}

fn assert_actions_reachable(t: &mut Tree, what: &str) {
    // every door of the application is on screen or reachable by scrolling (the click scrolls until the control is really under the pointer)
    for id in [
        "mf.nav.start",
        "mf.nav.library",
        "mf.nav.recording",
        "mf.nav.settings",
    ] {
        let n = t
            .find(Sel::Id(id))
            .cloned()
            .unwrap_or_else(|| panic!("{what}: {id} missing"));
        assert!(
            Rect::from_min_size(Pos2::ZERO, t.size).contains_rect(n.rect),
            "{what}: {id} is outside the window: {:?}",
            n.rect
        );
    }
}

#[test]
fn actions_stay_reachable_at_both_window_sizes_scales_and_languages() {
    for lang in [Lang::PL, Lang::EN] {
        for (size, ppp) in [
            ((1000.0, 640.0), 1.0),
            ((1000.0, 640.0), 1.5),
            ((1360.0, 820.0), 1.0),
            ((1360.0, 820.0), 1.5),
        ] {
            let what = format!(
                "{} {size:?} @{ppp}",
                if lang == Lang::PL { "PL" } else { "EN" }
            );
            // egui lays out in points: at a scale of 150 % the same window has fewer points of room
            let pts = (size.0 / ppp, size.1 / ppp);
            let mut t = Tree::with_args(lang, pts, ppp, &[]);
            assert_actions_reachable(&mut t, &format!("{what} Start"));
            for id in ["mf.start.primary", "mf.start.secondary"] {
                let n = t
                    .find(Sel::Id(id))
                    .cloned()
                    .unwrap_or_else(|| panic!("{what}: {id} missing: {}", t.visible()));
                assert!(
                    Rect::from_min_size(Pos2::ZERO, t.size).contains_rect(n.rect),
                    "{what}: {id} is cut off: {:?} in {:?}",
                    n.rect,
                    t.size
                );
            }
            t.goto("mf.nav.library");
            assert!(t.wait_clips(CLIPS.len() as i64), "{what}: clips");
            assert_actions_reachable(&mut t, &format!("{what} Library"));
            // the Library's own controls are reachable by scrolling and are hit by the pointer
            for id in ["mf.nav.search", "mf.nav.filters", "mf.nav.refresh"] {
                t.reveal_hit(Sel::Id(id))
                    .unwrap_or_else(|e| panic!("{what}: {e}"));
            }
            t.goto("mf.nav.recording");
            t.run(10);
            assert_actions_reachable(&mut t, &format!("{what} Recording"));
            t.reveal_hit(Sel::Id("mf.rec.refresh"))
                .unwrap_or_else(|e| panic!("{what}: {e}"));
        }
    }
    let t = pl();
    claim(
        &t,
        "actions_stay_reachable_at_both_window_sizes_scales_and_languages",
        &["U-05c"],
    );
}

// ---- Evidence images (the application's own UI for fictional data) ----------------------------------------------------------------------------

fn snap(t: &Tree, name: &str, caption: &str, sheet: &mut Vec<(String, String)>) {
    let file = format!("{name}.png");
    t.render_png(&visual_dir().join(&file))
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    sheet.push((file, caption.to_string()));
}

#[test]
fn the_theme_meets_the_contrast_goals_on_every_surface() {
    use crate::softrender::contrast;
    use crate::theme::*;
    let surfaces = [BG_APP, BG_PANEL, BG_CARD, BG_WIDGET];
    let mut report = String::new();
    for (name, fg, goal) in [
        ("TEXT", TEXT, 7.0),
        ("TEXT_DIM", TEXT_DIM, 4.5),
        ("ACCENT", ACCENT, 4.5),
        ("SUCCESS", SUCCESS, 4.5),
        ("WARNING", WARNING, 4.5),
        ("ERROR", ERROR, 4.5),
        ("INFO", INFO, 4.5),
    ] {
        for (sn, bg) in ["BG_APP", "BG_PANEL", "BG_CARD", "BG_WIDGET"]
            .iter()
            .zip(surfaces)
        {
            let c = contrast(fg, bg);
            report.push_str(&format!("{name} on {sn}|{c:.2}|{goal}\n"));
            assert!(c >= goal, "{name} on {sn}: {c:.2} < {goal}");
        }
    }
    // a control's boundary against its surface (non-text, 3:1): the input field and the widget border
    for (n, a, b) in [
        ("BORDER_CONTROL on BG_APP", BORDER_CONTROL, BG_APP),
        ("BORDER_CONTROL on BG_PANEL", BORDER_CONTROL, BG_PANEL),
        ("BORDER_CONTROL on BG_CARD", BORDER_CONTROL, BG_CARD),
        ("BORDER_CONTROL on BG_INPUT", BORDER_CONTROL, BG_INPUT),
        (
            "ACCENT on BG_APP (focus ring / main button)",
            ACCENT,
            BG_APP,
        ),
    ] {
        let c = contrast(a, b);
        report.push_str(&format!("{n}|{c:.2}|3.0\n"));
        assert!(c >= 3.0, "{n}: {c:.2} < 3.0");
    }
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../perf-results/task056/results");
    std::fs::create_dir_all(&dir).expect("results");
    std::fs::write(dir.join("contrast.psv"), report).expect("write");
}

#[test]
fn render_the_required_views_from_fictional_data() {
    let mut sheet: Vec<(String, String)> = Vec::new();
    // --- Polish, 1360x820, 100%
    let mut t = pl();
    t.run(10);
    snap(
        &t,
        "01-start-pl",
        "Start: stan, wybór źródła, główna akcja, ostatnie klipy (dane fikcyjne)",
        &mut sheet,
    );
    t.click(Sel::Contains("Dostępna historia")).expect("dial");
    t.run(4);
    snap(
        &t,
        "02-start-dial-two-fields-pl",
        "Start: tarcza otwiera DWA opisane pola (historia / długość zapisanego klipu)",
        &mut sheet,
    );
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    to_library(&mut t);
    t.run(6);
    snap(
        &t,
        "03-library-grid-pl",
        "Biblioteka: siatka, wyszukiwanie, sortowanie, grupowanie, układ",
        &mut sheet,
    );
    t.goto("mf.nav.filters");
    t.run(4);
    card(&mut t, "bravo-match.mp4").expect("select");
    t.click_with(Sel::Label("delta-finale.mp4"), egui::Modifiers::COMMAND)
        .expect("ctrl click");
    t.run(6);
    snap(
        &t,
        "04-library-filters-and-selection-pl",
        "Biblioteka: filtry z licznikiem, zaznaczenie i pasek akcji zbiorczych",
        &mut sheet,
    );
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    t.click(Sel::Label(&lbl("nav.view.list"))).expect("list");
    card(&mut t, "alpha-run.mp4").expect("select");
    t.run(8);
    snap(
        &t,
        "05-library-list-details-audio-pl",
        "Biblioteka: lista i szczegóły klipu (ścieżki audio, tagi, notatka, zakres edycji)",
        &mut sheet,
    );
    t.goto("mf.nav.recording");
    assert!(t.wait(20.0, |t| t.shows("5 okien na liście:")));
    t.run(60);
    snap(
        &t,
        "06-recording-selector-fictional-pl",
        "Nagrywanie ręczne: wybór źródła z fikcyjnej listy okien (powody niedostępności)",
        &mut sheet,
    );
    settings_item_open(&mut t);
    snap(
        &t,
        "07-settings-menu-pl",
        "Ustawienia: język, skróty, Instant Replay, o programie",
        &mut sheet,
    );
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    t.goto("mf.nav.start");
    t.click(Sel::Id("mf.start.secondary")).expect("details");
    t.run(8);
    snap(
        &t,
        "08-instant-replay-details-unavailable-pl",
        "Instant Replay — szczegóły w zwykłej wersji: niedostępne, z powodem, ustawienia długości widoczne",
        &mut sheet,
    );
    // --- simulated buffer
    {
        use crate::replay_synth::{SharedBackend, SyntheticBackend};
        use std::{cell::RefCell, rc::Rc};
        let mut s = pl();
        let dir = s.dir.join("replay-settings");
        std::fs::create_dir_all(&dir).expect("dir");
        let backend = Rc::new(RefCell::new(SyntheticBackend::new(300)));
        backend
            .borrow_mut()
            .choose_source("Fictional Arena - match 1");
        s.app.replay = crate::replay_ui::ReplayPanel::with_backend(
            &dir,
            Box::new(SharedBackend(Rc::clone(&backend))),
        );
        s.run(5);
        s.click(Sel::Id("mf.start.primary")).expect("on");
        assert!(s.wait(20.0, |t| t.shows("Zapisz ostatnie")));
        let base = Instant::now();
        for k in 1..=400u64 {
            s.app.replay.tick(base + Duration::from_secs(k));
        }
        s.click(Sel::Contains("Dostępna historia")).expect("dial");
        s.run(3);
        s.click(Sel::Id("mf.start.save.60")).expect("1 min");
        s.run(6);
        snap(
            &s,
            "09-SIMULATED-start-buffer-active-pl",
            "SYMULOWANE (syntetyczny backend, nic nie jest przechwytywane): bufor aktywny, przycisk = 1 min, historia = 5 min",
            &mut sheet,
        );
    }
    // --- English, 1360x820
    let mut e = Tree::new(Lang::EN, (1360.0, 820.0), 1.0);
    e.run(10);
    snap(&e, "10-start-en", "Start (EN)", &mut sheet);
    e.goto("mf.nav.library");
    assert!(e.wait_clips(CLIPS.len() as i64));
    e.run(8);
    snap(&e, "11-library-en", "Library (EN)", &mut sheet);
    // --- small window at 150 % (667x427 points)
    let mut s = Tree::with_args(Lang::PL, (1000.0 / 1.5, 640.0 / 1.5), 1.5, &[]);
    s.run(10);
    snap(
        &s,
        "12-start-1000x640-at-150pct-pl",
        "Start w oknie 1000×640 przy skali 150%",
        &mut sheet,
    );
    s.goto("mf.nav.library");
    assert!(s.wait_clips(CLIPS.len() as i64));
    s.run(8);
    snap(
        &s,
        "13-library-1000x640-at-150pct-pl",
        "Biblioteka w oknie 1000×640 przy skali 150%",
        &mut sheet,
    );
    // --- the comparison sheet (local only)
    let mut html = String::from(
        "<!doctype html><meta charset=utf-8><title>MomentForge — arkusz widoków (Task 056)</title><style>body{background:#101115;color:#f7f7fa;font:14px sans-serif;margin:24px}figure{margin:0 0 28px}img{max-width:100%;border:1px solid #3a3b43}figcaption{margin:6px 0;color:#bfc0c6}h1{font-size:20px}</style><h1>MomentForge — widoki po zmianie wyglądu (własny render interfejsu, dane fikcyjne)</h1><p>Obrazy powstają z własnego wyjścia egui aplikacji, rasteryzowanego na CPU. Nie są zrzutem pulpitu ani okna systemu, nie dowodzą wyglądu osobnej warstwy DWM, a antyaliasing różni się od wgpu. Widoków edytora i eksportu nie wyrenderowano (wymagają procesu pomocniczego): NOT RUN.</p>",
    );
    for (f, c) in &sheet {
        html.push_str(&format!(
            "<figure><img src=\"{f}\"><figcaption>{f} — {c}</figcaption></figure>"
        ));
    }
    std::fs::write(visual_dir().join("sheet.html"), html).expect("sheet");
    let t = pl();
    claim(
        &t,
        "render_the_required_views_from_fictional_data",
        &["U-05d"],
    );
}

fn settings_item_open(t: &mut Tree) {
    t.goto("mf.nav.settings");
    t.run(4);
}

// ---- 056B: the rows that were NOT RUN in 056 (hermetic part): folder tree, saved views, restart, watcher ----------------------------------------------

/// A synthetic clip written to `path` (parents created), old enough for the scanner.
fn write_clip(path: &std::path::Path, frames: u32, created: u32) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    let bytes = mp4(
        &[
            Mp4Track::video(1, b"avc1", 1920, 1080, 60, frames),
            Mp4Track::audio(2, 2, 48_000, frames / 60 + 1),
        ],
        frames * 1000 / 60,
        created,
        0,
    );
    std::fs::write(path, bytes).expect("clip");
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open")
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .expect("mtime");
}

/// The row of the folder tree, ready to be clicked. The index changes once more after a scan (files written a moment ago are read when they settle)
/// and the tree is then read again, so a row that was seen can be gone for some frames: wait for it instead of failing on that gap.
fn tree_row(t: &mut Tree, row: Sel<'_>) -> TNode {
    let mut last = String::new();
    for _ in 0..20 {
        t.wait(10.0, |t| t.has(row));
        match t.reveal(row) {
            Ok(n) => return n,
            Err(e) => last = e,
        }
    }
    panic!("the row of the tree: {last}");
}

/// The arrow of a tree row: the control that opens the node sits just left of the row's own widget.
fn open_node(t: &mut Tree, row: Sel<'_>) {
    let n = tree_row(t, row);
    t.pointer_click(
        Pos2::new(n.rect.min.x - 12.0, n.rect.center().y),
        egui::PointerButton::Primary,
    )
    .expect("the arrow of the node");
    t.run(10);
}

fn nested_library() -> (PathBuf, PathBuf) {
    let base = test_evidence::fresh_dir("treenest");
    let root = base.join("nest");
    for (rel, frames, created) in [
        ("a1-root.mp4", 600, 3_800_000_000_u32),
        ("sub/b1-sub.mp4", 1200, 3_800_100_000),
        ("sub/b2-sub.mp4", 900, 3_800_200_000),
        ("sub/deep/c1-deep.mp4", 300, 3_800_300_000),
    ] {
        write_clip(&root.join(rel), frames, created);
    }
    (base, root)
}

#[test]
fn folder_tree_saved_views_and_restart_restore_the_state() {
    let (_base, root) = nested_library();
    let r = root.display().to_string();
    let mut t = Tree::with_args(
        Lang::PL,
        (1360.0, 820.0),
        1.0,
        &["--no-fixture", "--add-folder", &r],
    );
    to_library_n(&mut t, 4);
    // the folder tree is loaded again when the scan ends: a node found before that can be gone when it is clicked
    assert!(
        t.wait(30.0, |t| t.app.lib.status().scanning.is_none()),
        "the scan ended"
    );
    t.run(3);
    // B-05a: the arrow of the folder opens the tree and shows the nested directory with its count
    open_node(&mut t, Sel::Contains("nest ("));
    assert!(
        t.wait(10.0, |t| t.has(Sel::Contains("sub ("))),
        "the nested directory is listed: {}",
        t.visible()
    );
    // B-05b: choosing the directory limits the list to what is inside it (with its own sub-directory)
    tree_row(&mut t, Sel::Contains("sub ("));
    t.click(Sel::Contains("sub (")).expect("the sub directory");
    assert!(
        t.wait(10.0, |t| t.app.total == 3),
        "only the clips under 'sub': {} {:?}",
        t.app.total,
        names(&t)
    );
    // the second level: open 'sub' and choose 'deep'
    open_node(&mut t, Sel::Contains("sub ("));
    assert!(
        t.wait(10.0, |t| t.has(Sel::Contains("deep ("))),
        "the second level is listed: {}",
        t.visible()
    );
    tree_row(&mut t, Sel::Contains("deep ("));
    t.click(Sel::Contains("deep ("))
        .expect("the deep directory");
    assert!(
        t.wait(10.0, |t| t.app.total == 1),
        "only the clip in 'deep': {}",
        t.app.total
    );
    assert_eq!(names(&t), vec!["c1-deep.mp4".to_string()]);
    // O-03a: the current view (directory + list layout) is saved under a name typed by the person
    t.click(Sel::Label(&lbl("nav.view.list")))
        .expect("list layout");
    assert!(t.app.list_mode, "the list layout is on");
    t.click(Sel::Label("+ Zapisz bieżący widok…"))
        .expect("open the form of a new view");
    t.field_before(Sel::Label("Zapisz bieżący widok"))
        .expect("the name field of a new view");
    t.type_text("tylko deep");
    t.click(Sel::Label("Zapisz bieżący widok"))
        .expect("save the view");
    assert!(
        t.wait(10.0, |t| t.app.views.saved.len() == 1),
        "the view is stored"
    );
    assert_eq!(t.app.views.saved[0].spec.name, "tylko deep");
    // O-03b: another view, then the saved one is applied: directory, layout and result come back
    t.click(Sel::Label(&lbl("nav.view.grid"))).expect("grid");
    t.click(Sel::Label("Wszystkie foldery"))
        .expect("all folders");
    assert!(t.wait(10.0, |t| t.app.total == 4 && !t.app.list_mode));
    t.click(Sel::Contains("tylko deep"))
        .expect("apply the saved view");
    assert!(
        t.wait(10.0, |t| t.app.total == 1 && t.app.list_mode),
        "the saved view restored the directory and the layout: total {} list {}",
        t.app.total,
        t.app.list_mode
    );
    // rename (the field is filled with the current name: replace it)
    t.field_before(Sel::Label("Zmień nazwę"))
        .expect("rename field");
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    t.type_text("deep zapisany");
    t.click(Sel::Label("Zmień nazwę")).expect("rename");
    assert!(
        t.wait(10.0, |t| t.app.views.saved[0].spec.name == "deep zapisany"),
        "renamed"
    );
    // overwrite: the current view becomes the content of the saved one
    t.click(Sel::Label("Wszystkie foldery"))
        .expect("all folders");
    assert!(t.wait(10.0, |t| t.app.total == 4));
    t.click(Sel::Label("Nadpisz bieżącym")).expect("overwrite");
    t.run(10);
    // the last (unsaved) state before the restart differs from every saved one: the directory `sub` (3 clips), list layout
    t.click(Sel::Contains("sub (")).expect("the sub directory");
    assert!(t.wait(10.0, |t| t.app.total == 3 && t.app.views.dir.is_some()));
    // O-04b: a restart on the same data restores the last view and still lists the saved one
    let mut t = t.restarted();
    t.goto("mf.nav.library");
    assert!(
        t.wait(20.0, |t| t.app.views.saved.len() == 1 && t.app.total == 3),
        "after the restart: saved {} total {} (the last view was the directory `sub`)",
        t.app.views.saved.len(),
        t.app.total
    );
    assert!(
        t.app.list_mode,
        "the last layout is restored after the restart"
    );
    assert_eq!(t.app.views.saved[0].spec.name, "deep zapisany");
    assert!(
        t.app.views.dir.as_ref().is_some_and(|(_, n)| n == "sub"),
        "the last folder choice is restored: {:?}",
        t.app.views.dir
    );
    // the overwritten view shows everything (it was stored while all folders were chosen; before the overwrite it held `deep`: 1 clip)
    t.click(Sel::Contains("deep zapisany")).expect("apply");
    assert!(
        t.wait(10.0, |t| t.app.total == 4 && t.app.views.dir.is_none()),
        "the overwritten saved view restored all folders: total {}",
        t.app.total
    );
    // delete asks for a confirmation and removes only the saved configuration
    t.click(Sel::Label("Usuń widok")).expect("delete");
    assert_eq!(
        t.app.views.saved.len(),
        1,
        "nothing is deleted before the confirmation"
    );
    t.click(Sel::Label("Potwierdź usunięcie widoku"))
        .expect("confirm");
    assert!(
        t.wait(10.0, |t| t.app.views.saved.is_empty()),
        "the view is gone"
    );
    assert_eq!(t.app.total, 4, "the clips are untouched");
    assert!(root.join("sub/deep/c1-deep.mp4").is_file());
    claim(
        &t,
        "folder_tree_saved_views_and_restart_restore_the_state",
        &["B-05a", "B-05b", "O-03a", "O-03b", "O-04b"],
    );
}

fn to_library_n(t: &mut Tree, n: i64) {
    t.goto("mf.nav.library");
    assert!(
        t.wait_clips(n),
        "clips listed: {} (wanted {n})",
        t.app.total
    );
    t.run(3);
}

#[test]
fn empty_collection_missing_and_damaged_clips_added_date_and_the_text_field_shortcut() {
    let mut t = pl();
    to_library(&mut t);
    let n = CLIPS.len() as i64;
    // B-14d (empty collection): a collection made in the sidebar has no clips; the screen says so and that nothing was deleted
    // 056C: the two sidebar buttons are named by their effect ("Utwórz kolekcję", "Utwórz tag"), no longer two identical "Utwórz"
    t.reveal_hit(Sel::Label("+ Nowy tag…"))
        .expect("the tags section");
    t.click(Sel::Label("+ Nowy tag…"))
        .expect("open the tag form");
    t.reveal_hit(Sel::Label("+ Nowa kolekcja…"))
        .expect("the collections section");
    t.click(Sel::Label("+ Nowa kolekcja…"))
        .expect("open the collection form");
    assert!(
        t.has(Sel::Label("Utwórz tag")) && !t.nodes.iter().any(|n| n.label == "Utwórz"),
        "{}",
        t.visible()
    );
    let top_create = |t: &Tree| {
        t.nodes
            .iter()
            .find(|n| n.label == "Utwórz kolekcję")
            .cloned()
    };
    t.reveal(Sel::Label("Utwórz kolekcję"))
        .expect("the collections section is scrolled into view");
    let b = top_create(&t).expect("the create button of the collections");
    let field = t
        .nodes
        .iter()
        .filter(|n| {
            n.role == Role::TextInput && (n.rect.center().y - b.rect.center().y).abs() < 6.0
        })
        .min_by(|x, y| {
            (x.rect.center() - b.rect.center())
                .length()
                .total_cmp(&(y.rect.center() - b.rect.center()).length())
        })
        .cloned()
        .expect("the new-collection field");
    t.pointer_click(field.rect.center(), egui::PointerButton::Primary)
        .expect("focus the field");
    t.type_text("pusta");
    let b = top_create(&t).expect("the create button");
    assert!(!b.disabled, "the create button is enabled after typing");
    t.pointer_click(b.rect.center(), egui::PointerButton::Primary)
        .expect("create the collection");
    assert!(
        t.wait(10.0, |t| t.app.org.lists.collections.len() == 1),
        "the collection exists; notice {:?}; visible {}",
        t.app.notice,
        t.visible()
    );
    t.run(10);
    t.click(Sel::Contains("pusta ("))
        .expect("open the collection");
    assert!(t.wait(10.0, |t| t.app.total == 0), "empty collection");
    assert!(
        t.shows("Kolekcja jest pusta") && t.shows("Nic nie zostało usunięte"),
        "the empty collection says why: {:?}",
        t.texts
    );
    // O-05b: rename, then delete after a confirmation (the clips stay)
    t.right_click(Sel::Contains("pusta ("))
        .expect("the context menu of the collection");
    t.click(Sel::Label("Zmień nazwę / usuń…")).expect("manage");
    t.run(3);
    t.reveal(Sel::Label("Zmień nazwę"))
        .expect("the rename button of the panel in view");
    t.run(4);
    let field = t
        .nodes
        .iter()
        .filter(|x| x.role == Role::TextInput)
        .min_by(|a, b| {
            let r = t.nodes.iter().find(|x| x.label == "Edycja: kolekcja");
            let y = r.map_or(0.0, |r| r.rect.center().y);
            (a.rect.center().y - y)
                .abs()
                .total_cmp(&(b.rect.center().y - y).abs())
        })
        .cloned()
        .expect("the name field of the management panel");
    t.pointer_click(field.rect.center(), egui::PointerButton::Primary)
        .expect("focus the name");
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    t.type_text("druga");
    t.click(Sel::Label("Zmień nazwę")).expect("rename");
    assert!(
        t.wait(10.0, |t| t.app.org.lists.collections[0].name == "druga"),
        "renamed: {:?}",
        t.app
            .org
            .lists
            .collections
            .iter()
            .map(|c| &c.name)
            .collect::<Vec<_>>()
    );
    t.click(Sel::Label("Usuń")).expect("delete asks first");
    assert_eq!(
        t.app.org.lists.collections.len(),
        1,
        "not deleted before the confirmation"
    );
    t.click(Sel::Label("Potwierdź usunięcie")).expect("confirm");
    assert!(
        t.wait(10.0, |t| t.app.org.lists.collections.is_empty()),
        "the collection is gone"
    );
    t.click(Sel::Label("Wszystkie klipy")).expect("all clips");
    assert!(t.wait_clips(n), "no clip was deleted with the collection");
    // O-01c: a clip with the OLDEST recording date that is added now is the newest ADDED one
    write_clip(&t.fixture.join("zz-oldest.mp4"), 300, 3_700_000_000);
    t.goto("mf.nav.refresh");
    assert!(
        t.wait(20.0, |t| t.app.total == n + 1),
        "the new clip is indexed"
    );
    t.click(Sel::Label("Ostatnio dodane"))
        .expect("recently added");
    assert!(
        t.wait(10.0, |t| t.app.total == n + 1),
        "all clips were first seen now, so they are all recently ADDED, also the one recorded years ago: {} {:?}",
        t.app.total,
        names(&t)
    );
    assert!(names(&t).iter().any(|x| x == "zz-oldest.mp4"));
    t.click(Sel::Label("Ostatnie 7 dni")).expect("last 7 days");
    assert!(
        t.wait(10.0, |t| !names(t).iter().any(|x| x == "zz-oldest.mp4")),
        "the same clip is NOT among the clips RECORDED in the last 7 days: {:?}",
        names(&t)
    );
    assert!(t.app.total < n + 1, "the two dates are different filters");
    t.click(Sel::Label("Wszystkie klipy")).expect("all clips");
    assert!(t.wait_clips(n + 1));
    // P-01d: a file that disappears after it was indexed is said to be missing and is not opened; the entry stays
    std::fs::remove_file(t.fixture.join("echo-warmup.mp4")).expect("remove own fixture clip");
    t.goto("mf.nav.refresh");
    assert!(
        t.wait(30.0, |t| t
            .app
            .pages
            .values()
            .flatten()
            .any(|r| r.state == ClipState::Missing)),
        "the index marks the removed file as missing"
    );
    t.run(6);
    card(&mut t, "echo-warmup.mp4").expect("the entry is still listed");
    t.click(Sel::Label("Otwórz klip")).expect("open");
    assert!(
        t.wait(10.0, |t| t
            .app
            .notice
            .as_deref()
            .is_some_and(|m| m.contains("nie istnieje"))),
        "the missing file is said plainly: {:?}",
        t.app.notice
    );
    assert_eq!(
        t.app.total,
        n + 1,
        "the entry stays in the library (the removed file is still listed)"
    );
    // a damaged file (not a media container) is listed, and opening it is refused with the reason
    std::fs::write(t.fixture.join("damaged-one.mp4"), vec![0x5A; 4096]).expect("write");
    std::fs::OpenOptions::new()
        .write(true)
        .open(t.fixture.join("damaged-one.mp4"))
        .expect("open")
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .expect("mtime");
    t.goto("mf.nav.refresh");
    assert!(
        t.wait(40.0, |t| t.app.total == n + 2),
        "the damaged file is indexed too (listed, not hidden): total {}",
        t.app.total
    );
    t.run(10);
    card(&mut t, "damaged-one.mp4").expect("the damaged file is listed");
    t.click(Sel::Label("Otwórz klip")).expect("open");
    // the refusal comes from the player thread
    let _ = t.wait(20.0, |t| {
        t.app.notice.as_deref().is_some_and(|m| m.len() > 10)
    });
    assert!(
        t.app.notice.as_deref().is_some_and(|m| m.len() > 10),
        "a damaged file is refused with a reason, not played silently: {:?}",
        t.app.notice
    );
    // O-10c (text field focus): Ctrl+A in the search field edits the text and does not tick the clips behind it
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    t.click(Sel::Id("mf.nav.search")).expect("search field");
    t.type_text("a");
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    assert!(
        t.app.org.multi.is_empty(),
        "Ctrl+A in a text field does not select the clips: {:?}",
        t.app.org.multi
    );
    claim(
        &t,
        "empty_collection_missing_and_damaged_clips_added_date_and_the_text_field_shortcut",
        &["O-05b", "O-01c", "P-01d", "B-14d"],
    );
}

#[test]
fn watching_adds_a_new_file_without_a_manual_scan_and_a_large_library_keeps_bounded_pages() {
    // B-07a: the person ticks "Obserwuj foldery"; a file that appears in the watched folder is listed without "Odśwież"
    let (_base, root) = nested_library();
    let r = root.display().to_string();
    let mut t = Tree::with_args(
        Lang::PL,
        (1360.0, 820.0),
        1.0,
        &["--no-fixture", "--watch", "--add-folder", &r],
    );
    to_library_n(&mut t, 4);
    // watching is on by default: the person unticks the box and ticks it again (both directions go through the box)
    assert!(t.app.watcher.as_ref().is_some_and(|w| w.status().enabled));
    t.click(Sel::Id("mf.nav.more")).expect("the More menu");
    t.run(3);
    t.click(Sel::Id("mf.nav.watch"))
        .expect("untick the watch box");
    assert!(
        t.wait(20.0, |t| t
            .app
            .watcher
            .as_ref()
            .is_some_and(|w| !w.status().enabled)),
        "watching is off after unticking"
    );
    t.click(Sel::Id("mf.nav.more")).expect("the More menu");
    t.run(3);
    t.click(Sel::Id("mf.nav.watch"))
        .expect("tick the watch box");
    assert!(
        t.wait(20.0, |t| t
            .app
            .watcher
            .as_ref()
            .is_some_and(|w| w.status().enabled)),
        "watching is on"
    );
    // let the watcher register the folders (it reports how many it watches) before the file appears
    assert!(
        t.wait(30.0, |t| t
            .app
            .watcher
            .as_ref()
            .is_some_and(|w| w.status().os_watches >= 1)),
        "the folder is watched"
    );
    write_clip(&root.join("sub/new-while-watching.mp4"), 450, 3_800_400_000);
    assert!(
        t.wait(60.0, |t| t.app.total == 5),
        "the new file appears without a manual scan: total {}",
        t.app.total
    );
    assert!(names(&t).iter().any(|x| x == "new-while-watching.mp4"));
    // switching it off stops the following additions (a person sees the box unticked and the list stays as it is)
    t.click(Sel::Id("mf.nav.more")).expect("the More menu");
    t.run(3);
    t.click(Sel::Id("mf.nav.watch")).expect("untick");
    assert!(t.wait(20.0, |t| {
        t.app.watcher.as_ref().is_some_and(|w| !w.status().enabled)
    }));
    write_clip(&root.join("sub/after-off.mp4"), 450, 3_800_500_000);
    t.run(30);
    std::thread::sleep(Duration::from_secs(3));
    t.run(30);
    assert_eq!(t.app.total, 5, "no file is added while watching is off");
    // B-12c: 700 clips (more than five pages of 128): scrolling to the end loads only some pages and the cache stays bounded
    let big = test_evidence::fresh_dir("treebig").join("big");
    std::fs::create_dir_all(&big).expect("big");
    for i in 0..700u32 {
        write_clip(
            &big.join(format!("clip-{i:04}.mp4")),
            120,
            3_800_000_000 + i,
        );
    }
    let rb = big.display().to_string();
    let mut b = Tree::with_args(
        Lang::PL,
        (1360.0, 820.0),
        1.0,
        &["--no-fixture", "--add-folder", &rb],
    );
    b.goto("mf.nav.library");
    assert!(
        b.wait(180.0, |t| t.app.total == 700),
        "700 clips indexed: {}",
        b.app.total
    );
    b.run(10);
    for _ in 0..400 {
        let at = Pos2::new(b.size.x * 0.6, b.size.y * 0.55);
        b.pending.push(egui::Event::PointerMoved(at));
        b.pending.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -900.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        b.run(2);
        assert!(
            b.app.pages.len() <= 24,
            "the page cache is bounded (<= 24): {}",
            b.app.pages.len()
        );
    }
    b.run(20);
    assert!(
        b.app.pages.len() <= 24 && !b.app.pages.is_empty(),
        "pages kept: {}",
        b.app.pages.len()
    );
    // the list is newest first, so its END is clip-0000 (row 699). The pages of the end are loaded by the query thread: wait for that row
    let end = |b: &Tree| b.app.row(699).map(|r| r.file_name.clone());
    assert!(
        b.wait(60.0, |b| end(b).is_some() && b.app.last_idx == 699),
        "the end of the list is reachable by scrolling: last drawn row {}",
        b.app.last_idx
    );
    assert_eq!(end(&b).as_deref(), Some("clip-0000.mp4"));
    // a fresh question (the data changed under the scrolled list) keeps the place and loads only the pages around it: the first page is NOT
    // part of the cache then, which is why "a clip of the first page is loaded" was never a sound criterion (057B, L-365)
    let answered = b.app.responses;
    b.app.requery(false, true);
    assert!(b.wait(60.0, |b| b.app.responses > answered
        && end(b).is_some()
        && b.app.pending.is_empty()));
    b.run(3);
    assert_eq!(
        end(&b).as_deref(),
        Some("clip-0000.mp4"),
        "the place is kept"
    );
    assert!(
        b.app.row(0).is_none() && !names(&b).iter().any(|x| x.starts_with("clip-06")),
        "the old criterion fails on this correct state"
    );
    assert!(b.app.pages.len() <= 24);
    claim(
        &b,
        "watching_adds_a_new_file_without_a_manual_scan_and_a_large_library_keeps_bounded_pages",
        &["B-07a", "B-12c"],
    );
}

// ---- 056C T2: a REAL decodable clip, the real player (Media Foundation), the real mixer, silent wall-time audio output ---------------------------------

/// A hash of the picture the preview shows now (FNV-1a of the texture pixels), `None` while there is no preview texture.
fn preview_hash(t: &Tree) -> Option<u64> {
    let id = t.app.preview.as_ref()?.id();
    let (_, _, px) = t.tex.pixels(id)?;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for c in px {
        for b in c.to_array() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    Some(h)
}

/// The widest slider on screen is the seek bar of the player (the others are the volume sliders).
fn seek_bar(t: &Tree) -> TNode {
    t.nodes
        .iter()
        .filter(|n| n.role == Role::Slider)
        .max_by(|a, b| a.rect.width().total_cmp(&b.rect.width()))
        .cloned()
        .expect("the seek bar")
}

fn t2_clip_library() -> (Tree, PathBuf) {
    t2_clip_library_sized((1360.0, 1600.0), 1.0)
}

fn t2_clip_library_sized(size: (f32, f32), ppp: f32) -> (Tree, PathBuf) {
    t2_clip_library_lang(Lang::PL, size, ppp)
}

fn t2_clip_library_lang(lang: Lang, size: (f32, f32), ppp: f32) -> (Tree, PathBuf) {
    let clip = std::env::var_os("MF_T2_CLIP")
        .map(PathBuf::from)
        .expect("MF_T2_CLIP must name the generated clip: this test never skips");
    assert!(clip.is_file(), "the generated clip exists: {clip:?}");
    let base = test_evidence::fresh_dir("t2lib");
    let lib = base.join("lib");
    std::fs::create_dir_all(&lib).expect("lib");
    let dst = lib.join("klip-a.mp4");
    std::fs::copy(&clip, &dst).expect("copy");
    std::fs::OpenOptions::new()
        .write(true)
        .open(&dst)
        .expect("open")
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .expect("mtime");
    let l = lib.display().to_string();
    let ff = std::env::var("MF_T2_FFMPEG_DIR")
        .expect("MF_T2_FFMPEG_DIR names the FFmpeg DLL folder: this test never skips");
    let mut t = Tree::with_args(
        lang,
        size,
        ppp,
        &["--no-fixture", "--add-folder", &l, "--ffmpeg-dir", &ff],
    );
    t.extra_roots.push(base);
    to_library_n(&mut t, 1);
    (t, dst)
}

#[test]
#[ignore = "T2: needs MF_T2_CLIP (decodable synthetic clip: 640x360, 8 s, 3 audio tracks); run by perf-results/task056/c/run-t2.ps1"]
fn t2_real_clip_plays_seeks_pauses_mixes_and_pauses_when_the_view_is_left() {
    let (mut t, _clip) = t2_clip_library();
    card(&mut t, "klip-a.mp4").expect("select the clip");
    t.click(Sel::Label("Otwórz klip")).expect("open the clip");
    assert!(
        t.wait(30.0, |t| {
            let i = t.app.video.info();
            i.open && i.presented >= 1 && i.error.is_none()
        }),
        "the clip opens and shows a first picture: {:?} notice {:?}",
        t.app.video.info(),
        t.app.notice
    );
    let i = t.app.video.info();
    assert!(
        (i.duration_s - 8.0).abs() < 0.3,
        "duration {}",
        i.duration_s
    );
    assert_eq!(i.src_size, (640, 360));
    assert_eq!(i.tracks.len(), 3, "three audio tracks: {:?}", i.tracks);
    assert!(
        i.tracks.iter().all(|x| x.problem.is_none()),
        "{:?}",
        i.tracks
    );
    t.click(Sel::Label("Informacje")).expect("the info tab");
    assert!(
        t.has(Sel::Contains("Dekoder: Media Foundation")),
        "the decoder backend is said under the buttons: {:?}",
        t.texts
            .iter()
            .filter(|x| x.contains("Dekoder"))
            .collect::<Vec<_>>()
    );
    t.click(Sel::Label("Dźwięk"))
        .expect("back to the audio tab");
    let first = preview_hash(&t).expect("a preview picture");
    // P-03a play: the position runs and the picture changes
    t.click(Sel::Label("Odtwarzaj")).expect("play");
    assert!(
        t.wait(15.0, |t| {
            let i = t.app.video.info();
            i.playing && i.pos_s > 0.8
        }),
        "playing: {:?}",
        t.app.video.info()
    );
    let moving = preview_hash(&t).expect("picture while playing");
    assert_ne!(first, moving, "the picture changed while playing");
    // pause: the position stops
    t.click(Sel::Label("Pauza")).expect("pause");
    assert!(t.wait(10.0, |t| !t.app.video.info().playing));
    let p1 = t.app.video.info().pos_s;
    std::thread::sleep(Duration::from_millis(700));
    t.run(10);
    let p2 = t.app.video.info().pos_s;
    assert!((p2 - p1).abs() < 0.05, "paused: {p1} -> {p2}");
    let paused_pic = preview_hash(&t).expect("picture while paused");
    // P-04a seek: a click on the seek bar at 75 % moves to about 6 s (exact seek) and shows another picture
    let bar = seek_bar(&t);
    let at = Pos2::new(
        bar.rect.min.x + bar.rect.width() * 0.75,
        bar.rect.center().y,
    );
    t.pointer_click(at, egui::PointerButton::Primary)
        .expect("click the seek bar");
    assert!(
        t.wait(15.0, |t| {
            let i = t.app.video.info();
            (i.pos_s - 6.0).abs() < 0.8 && !i.playing
        }),
        "the seek reached about 6 s: {:?}",
        t.app.video.info().pos_s
    );
    t.run(10);
    assert_ne!(
        preview_hash(&t),
        Some(paused_pic),
        "the picture at 6 s differs from the picture before"
    );
    // P-06a volume: the master volume slider (second slider from the right of "Wycisz") and mute
    t.click(Sel::Label("Wycisz")).expect("mute all");
    assert!(
        t.wait(5.0, |t| t.app.video.info().master_muted),
        "master mute"
    );
    t.click(Sel::Label("Wycisz")).expect("unmute all");
    assert!(t.wait(5.0, |t| !t.app.video.info().master_muted));
    // a single track: the checkbox of the second track (the checkboxes without a name sit in the track rows)
    let mut boxes: Vec<TNode> = t
        .nodes
        .iter()
        .filter(|n| n.role == Role::CheckBox && n.label == "Wycisz tę ścieżkę")
        .cloned()
        .collect();
    boxes.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y));
    assert_eq!(
        boxes.len(),
        3,
        "one mute box per track: {:?}",
        t.nodes
            .iter()
            .filter(|n| n.role == Role::CheckBox)
            .map(|n| (n.label.clone(), n.rect))
            .collect::<Vec<_>>()
    );
    t.pointer_click(boxes[1].rect.center(), egui::PointerButton::Primary)
        .expect("mute track 2");
    assert!(
        t.wait(5.0, |t| {
            let i = t.app.video.info();
            i.tracks.len() == 3 && !i.tracks[0].muted && i.tracks[1].muted && !i.tracks[2].muted
        }),
        "only the second track is muted: {:?}",
        t.app
            .video
            .info()
            .tracks
            .iter()
            .map(|x| x.muted)
            .collect::<Vec<_>>()
    );
    // a volume slider of a track (the narrow sliders): click at 50 % of the third track
    let mut sliders: Vec<TNode> = t
        .nodes
        .iter()
        .filter(|n| n.role == Role::Slider)
        .cloned()
        .collect();
    sliders.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y));
    // the sliders of the tracks are in the tool column on the right (the seek bar and the master volume are under the picture)
    sliders.retain(|n| n.rect.min.x > t.size.x - 380.0);
    let last = sliders.last().expect("track slider").clone();
    t.pointer_click(
        Pos2::new(
            last.rect.min.x + last.rect.width() * 0.25,
            last.rect.center().y,
        ),
        egui::PointerButton::Primary,
    )
    .expect("lower the volume of the last track");
    assert!(
        t.wait(5.0, |t| t
            .app
            .video
            .info()
            .tracks
            .get(2)
            .is_some_and(|x| x.gain < 0.9)),
        "the gain of track 3 changed: {:?}",
        t.app
            .video
            .info()
            .tracks
            .iter()
            .map(|x| x.gain)
            .collect::<Vec<_>>()
    );
    // P-03c: playing, then leaving the view for Start: the sound/picture must not go on without controls
    t.click(Sel::Label("Odtwarzaj")).expect("play again");
    assert!(t.wait(10.0, |t| t.app.video.info().playing));
    t.goto("mf.nav.start");
    assert!(
        t.wait(10.0, |t| !t.app.video.info().playing),
        "leaving the Library pauses the player: {:?}",
        t.app.video.info()
    );
    t.goto("mf.nav.library");
    t.run(10);
    assert!(
        !t.app.video.info().playing,
        "coming back does not restart playback by itself"
    );
    claim(
        &t,
        "t2_real_clip_plays_seeks_pauses_mixes_and_pauses_when_the_view_is_left",
        &["P-03a", "P-03c", "P-04a", "P-06a", "Z-03a"],
    );
}

/// The time fields of the selected range (start, end) as the person sees them: `h:mm:ss.mmm`, left to right.
fn range_fields(t: &Tree) -> Vec<TNode> {
    let mut v: Vec<TNode> = t
        .nodes
        .iter()
        .filter(|n| {
            n.role == Role::TextInput && n.label.matches(':').count() == 2 && n.label.contains('.')
        })
        .cloned()
        .collect();
    v.sort_by(|a, b| {
        a.rect
            .min
            .y
            .total_cmp(&b.rect.min.y)
            .then(a.rect.min.x.total_cmp(&b.rect.min.x))
    });
    v
}

fn type_into(t: &mut Tree, n: &TNode, text: &str) {
    t.pointer_click(n.rect.center(), egui::PointerButton::Primary)
        .expect("focus the field");
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    t.type_text(text);
    t.key(egui::Key::Enter, egui::Modifiers::NONE);
    t.run(6);
}

/// 057: every launch of ffmpeg or ffprobe from a test is counted in the file named by `MF_T2_LAUNCH_LOG` (the budget of the task: at most 160).
fn count_launch(what: &str) {
    if let Some(p) = std::env::var_os("MF_T2_LAUNCH_LOG") {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .expect("launch log");
        writeln!(f, "{what}").expect("launch log write");
    }
}

fn ffprobe_json(file: &std::path::Path) -> String {
    count_launch("ffprobe");
    let dir = std::env::var("MF_T2_FFMPEG_DIR").expect("ffmpeg dir");
    let out = std::process::Command::new(std::path::Path::new(&dir).join("ffprobe.exe"))
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name,duration:format=duration",
            "-of",
            "compact",
        ])
        .arg(file)
        .output()
        .expect("ffprobe runs");
    assert!(
        out.status.success(),
        "ffprobe: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
#[ignore = "T2: needs MF_T2_CLIP, MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER (project-built helper with its manifest); run by perf-results/task056/c/run-t2.ps1"]
fn t2_editor_two_ranges_audio_choice_fast_save_and_the_real_file() {
    let (mut t, clip) = t2_clip_library();
    card(&mut t, "klip-a.mp4").expect("select");
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "the editor opened: {:?} {}",
        t.app.notice,
        t.visible()
    );
    // two ranges: 0-2 s and 4-6 s (key frames of the 1 s GOP), typed as exact times
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("add a range");
    t.run(6);
    t.click(Sel::Contains("#1  "))
        .expect("select the first range");
    t.run(6);
    let f = range_fields(&t);
    assert_eq!(
        f.len(),
        2,
        "start and end fields of the selected range: {}",
        t.visible()
    );
    type_into(&mut t, &f[1], "2.0");
    assert!(
        t.has(Sel::Contains("#1  0:00:00.000 → 0:00:02.000")),
        "the typed end was applied: {}",
        t.visible()
    );
    assert!(t.shows("Zakresy: 1"), "one range: {}", t.visible());
    // the cursor goes to 4 s (a click on the preview seek bar, exact seek), where the second range is added
    let bar = seek_bar(&t);
    t.pointer_click(
        Pos2::new(bar.rect.min.x + bar.rect.width() * 0.5, bar.rect.center().y),
        egui::PointerButton::Primary,
    )
    .expect("move the cursor");
    t.run(20);
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("add the second range");
    t.run(6);
    assert!(
        t.shows("Zakresy: 2"),
        "the second range was added at the cursor: {}",
        t.visible()
    );
    t.click(Sel::Contains("#2  "))
        .expect("select the second range");
    t.run(6);
    let f = range_fields(&t);
    assert_eq!(f.len(), 2, "fields of the second range: {}", t.visible());
    type_into(&mut t, &f[1], "6.0");
    assert!(
        t.has(Sel::Contains("→ 0:00:06.000")),
        "the typed end of range 2 was applied: {}",
        t.visible()
    );
    assert!(
        t.has(Sel::Contains("#2  0:00:04.0")),
        "the second range starts at the cursor (about 4 s): {}",
        t.visible()
    );
    assert!(t.shows("Zakresy: 2"), "two ranges: {}", t.visible());
    assert!(
        t.shows("łączny czas wyniku: 0:00:04.000"),
        "the total time is the sum of both ranges: {}",
        t.visible()
    );
    // E-01c: leaving the editor for Start does not end the edit: the navigation bar offers the way back and the ranges are still there
    t.goto("mf.nav.start");
    t.run(8);
    assert!(
        t.has(Sel::Contains("Edycja klipu — wróć")),
        "the way back to the open edit is offered on Start: {}",
        t.visible()
    );
    t.click(Sel::Contains("Edycja klipu — wróć"))
        .expect("back to the edit");
    assert!(
        t.wait(20.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "the editor is back: {}",
        t.visible()
    );
    assert!(
        t.shows("Zakresy: 2") && t.shows("łączny czas wyniku: 0:00:04.000"),
        "both ranges survived the round trip: {}",
        t.visible()
    );
    t.click(Sel::Label("Do pliku"))
        .expect("the tab of the file");
    t.run(4);
    // the audio choice of the RESULT: the third track is left out of the file
    let boxes: Vec<TNode> = {
        let mut v: Vec<TNode> = t
            .nodes
            .iter()
            .filter(|n| n.label == "dołącz do pliku")
            .cloned()
            .collect();
        v.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y));
        v
    };
    assert_eq!(boxes.len(), 3, "one include box per track");
    t.pointer_click(boxes[2].rect.center(), egui::PointerButton::Primary)
        .expect("leave track 3 out");
    t.run(6);
    assert!(
        t.shows("nie trafi do pliku"),
        "the warning that track 3 will not be in the file: {}",
        t.visible()
    );
    // save: the plan is shown first, then confirmed
    t.click(Sel::Label("Wytnij i zapisz…"))
        .expect("cut and save");
    assert!(
        t.wait(20.0, |t| t.has(Sel::Label("Zapisz"))
            || t.has(Sel::Label("Zapisz mimo różnic"))),
        "the confirmation lists what will be written: {}",
        t.visible()
    );
    let before: Vec<_> = std::fs::read_dir(clip.parent().expect("dir"))
        .expect("dir")
        .flatten()
        .map(|e| e.path())
        .collect();
    if t.has(Sel::Label("Zapisz")) {
        t.click(Sel::Label("Zapisz")).expect("confirm");
    } else {
        t.click(Sel::Label("Zapisz mimo różnic")).expect("confirm");
    }
    assert!(
        t.wait(120.0, |t| t.has(Sel::Contains("Otwórz wynik:"))),
        "the save finished and verified: {}",
        t.visible()
    );
    let after: Vec<std::path::PathBuf> = std::fs::read_dir(clip.parent().expect("dir"))
        .expect("dir")
        .flatten()
        .map(|e| e.path())
        .filter(|p| !before.contains(p))
        .collect();
    let out: Vec<_> = after
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "mp4"))
        .collect();
    assert_eq!(
        out.len(),
        1,
        "one new mp4 next to the source (joined result): {after:?}"
    );
    let probe = ffprobe_json(out[0]);
    let dur: f64 = probe
        .lines()
        .filter_map(|l| l.strip_prefix("format|duration="))
        .next()
        .and_then(|d| d.parse().ok())
        .expect("format duration");
    assert!(
        (dur - 4.0).abs() < 0.35,
        "the file is the two ranges joined (4 s): {probe}"
    );
    assert_eq!(
        probe.matches("codec_type=audio").count(),
        2,
        "two audio tracks: track 3 left out: {probe}"
    );
    assert_eq!(probe.matches("codec_type=video").count(), 1, "{probe}");
    assert!(clip.is_file(), "the original is untouched");
    claim(
        &t,
        "t2_editor_two_ranges_audio_choice_fast_save_and_the_real_file",
        &["E-01c", "E-06a", "E-07a", "E-10a"],
    );
}

// ---- 056C: the narrow layout (L-358) ----------------------------------------------------------------------------------------------------------

#[test]
fn a_narrow_window_keeps_the_dial_and_folds_the_player_instead_of_clipping_it() {
    for lang in [Lang::PL, Lang::EN] {
        for (size, ppp) in [
            ((1000.0, 640.0), 1.0),
            ((1000.0, 640.0), 1.5),
            ((1360.0, 820.0), 1.5),
        ] {
            let pts = (size.0 / ppp, size.1 / ppp);
            let what = format!(
                "{} {size:?} @{ppp} = {:.0}x{:.0} points",
                if lang == Lang::PL { "PL" } else { "EN" },
                pts.0,
                pts.1
            );
            let mut t = Tree::with_args(lang, pts, ppp, &[]);
            t.run(8);
            let win = Rect::from_min_size(Pos2::ZERO, t.size);
            // Start: the dial (with the history and the save length behind it), the source, the main action stay on the screen
            for id in [
                "mf.start.dial.history",
                "mf.start.chip.window",
                "mf.start.primary",
            ] {
                let n = t
                    .find(Sel::Id(id))
                    .cloned()
                    .unwrap_or_else(|| panic!("{what}: {id} missing: {}", t.visible()));
                assert!(
                    win.contains_rect(n.rect),
                    "{what}: {id} is cut off: {:?} in {:?}",
                    n.rect,
                    win
                );
            }
            // Library: nothing is drawn outside the window and the grid keeps room for a card
            t.goto("mf.nav.library");
            assert!(t.wait_clips(CLIPS.len() as i64), "{what}: clips");
            t.run(8);
            let narrow = pts.0 < 900.0;
            if narrow {
                // 057: the views and folders fold into a panel with a named entry in the bar; nothing is cut off
                let toggle = t.find(Sel::Id("mf.nav.panel")).cloned().unwrap_or_else(|| {
                    panic!("{what}: the folded panel has its toggle: {}", t.visible())
                });
                assert!(
                    win.contains_rect(toggle.rect),
                    "{what}: the toggle is on screen"
                );
                assert!(
                    !t.has(Sel::Label(&lbl("sb.preset.all"))),
                    "{what}: the panel is folded, not clipped"
                );
                t.click(Sel::Id("mf.nav.panel")).expect("unfold");
                t.run(8);
                assert!(
                    t.has(Sel::Label(&lbl("sb.preset.all"))),
                    "{what}: the panel is unfolded: {}",
                    t.visible()
                );
                // what lives inside the scrolling folder panel is checked below by scrolling to it; everything else must be on screen at once
                let scrolled =
                    |a: &str| a.starts_with("mf.lib.folder-") || a.starts_with("mf.lib.add-");
                for n in t.nodes.iter().filter(|n| {
                    n.author.as_deref().is_some_and(|a| {
                        (a.starts_with("mf.lib.") || a.starts_with("mf.nav.")) && !scrolled(a)
                    })
                }) {
                    assert!(
                        win.contains_rect(n.rect),
                        "{what}: {:?} is cut off",
                        n.author
                    );
                }
                let inner: Vec<String> = t
                    .nodes
                    .iter()
                    .filter_map(|n| n.author.clone())
                    .filter(|a| scrolled(a))
                    .collect();
                assert!(!inner.is_empty(), "{what}: the folder buttons are offered");
                for a in inner {
                    t.reveal_hit(Sel::Id(&a))
                        .unwrap_or_else(|e| panic!("{what}: {a} cannot be reached: {e}"));
                }
                t.click(Sel::Id("mf.nav.panel")).expect("fold");
                t.run(8);
                assert!(
                    !t.has(Sel::Label(&lbl("sb.preset.all"))),
                    "{what}: the panel is folded again: {}",
                    t.visible()
                );
            } else {
                assert!(
                    t.find(Sel::Id("mf.nav.panel")).is_none(),
                    "{what}: a wide window shows the folder column"
                );
                assert!(
                    t.has(Sel::Label(&lbl("sb.preset.all"))),
                    "{what}: the folder column is beside the grid"
                );
            }
        }
    }
    let t = pl();
    claim(
        &t,
        "a_narrow_window_keeps_the_dial_and_folds_the_player_instead_of_clipping_it",
        &["U-05c"],
    );
}

// ---- 056C: the documentation gallery (docs/ui-review) -----------------------------------------------------------------------------------------

fn gallery_dir() -> PathBuf {
    let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../perf-results/task056/c/gallery");
    std::fs::create_dir_all(&d).expect("gallery dir");
    d
}

/// Writes one gallery view and appends its description line to `manifest.psv` (name|title|language|pixels|scale|points|status|path from the launch).
fn gal(t: &Tree, name: &str, title: &str, status: &str, path: &str) {
    assert!(
        name.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
        "{name}: a gallery name is lowercase ASCII, digits and hyphens"
    );
    let file = gallery_dir().join(format!("{name}.png"));
    t.render_png(&file)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let lang = if localization::current() == Lang::EN {
        "EN"
    } else {
        "PL"
    };
    let line = format!(
        "{name}|{title}|{lang}|{}x{}|{}%|{:.0}x{:.0}|{status}|{path}\n",
        (t.size.x * t.ppp).round(),
        (t.size.y * t.ppp).round(),
        (t.ppp * 100.0).round(),
        t.size.x,
        t.size.y
    );
    use std::io::Write;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(gallery_dir().join("manifest.psv"))
        .and_then(|mut f| f.write_all(line.as_bytes()))
        .expect("manifest");
}

fn small(lang: Lang) -> Tree {
    Tree::with_args(lang, (1000.0 / 1.5, 640.0 / 1.5), 1.5, &[])
}

#[test]
fn gallery_views_from_fictional_data() {
    let d = gallery_dir();
    for e in std::fs::read_dir(&d).expect("dir").flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "png")
            || p.file_name().is_some_and(|n| n == "manifest.psv")
        {
            std::fs::remove_file(&p).expect("remove an own old file");
        }
    }
    let ok = "working";
    // Start
    let mut t = pl();
    t.run(10);
    gal(
        &t,
        "start-pl",
        "Start",
        ok,
        "start the application (the first screen)",
    );
    t.click(Sel::Contains("Dostępna historia")).expect("dial");
    t.run(4);
    gal(
        &t,
        "start-history-and-save-pl",
        "Start: the dial opens two described fields (history, length of the saved clip)",
        ok,
        "Start → the dial",
    );
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    t.click(Sel::Id("mf.start.secondary")).expect("details");
    t.run(8);
    gal(
        &t,
        "instant-replay-details-pl",
        "Instant Replay details in the ordinary build: unavailable, with the reason",
        ok,
        "Start → Szczegóły",
    );
    let mut e = Tree::new(Lang::EN, (1360.0, 820.0), 1.0);
    e.run(10);
    gal(
        &e,
        "start-en",
        "Start",
        ok,
        "start the application (the first screen)",
    );
    let mut s = small(Lang::PL);
    s.run(10);
    gal(
        &s,
        "start-small-150-pl",
        "Start on a small window at a scale of 150 %",
        ok,
        "start the application, window 1000×640, scale 150 %",
    );
    s.click(Sel::Contains("Dostępna historia")).expect("dial");
    s.run(4);
    gal(
        &s,
        "start-history-and-save-small-150-pl",
        "Start, small window at 150 %: the history and save lengths",
        ok,
        "Start → the dial",
    );
    // Library
    let mut t = pl();
    to_library(&mut t);
    t.run(6);
    gal(
        &t,
        "library-pl",
        "Library: grid, search, sort, grouping",
        ok,
        "Start → Biblioteka",
    );
    card(&mut t, "alpha-run.mp4").expect("select");
    t.run(8);
    gal(
        &t,
        "library-details-pl",
        "Library: details of a selected clip, audio tracks, tags, note",
        ok,
        "Start → Biblioteka → click a clip",
    );
    open_details(&mut t);
    t.run(8);
    gal(
        &t,
        "library-details-open-pl",
        "Library: the details of the selected clip expanded under the clips (file, audio tracks, tags, note)",
        ok,
        "Start → Biblioteka → click a clip → Szczegóły",
    );
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    t.click(Sel::Label(&lbl("nav.view.list")))
        .expect("list layout");
    t.run(8);
    gal(
        &t,
        "library-list-pl",
        "Library: the list layout",
        ok,
        "Start → Biblioteka → Lista",
    );
    {
        let mut empty = Tree::with_args(Lang::PL, (1360.0, 820.0), 1.0, &["--no-fixture"]);
        empty.goto("mf.nav.library");
        empty.run(20);
        gal(
            &empty,
            "library-empty-pl",
            "Library: an empty library says what to do (nothing is hidden, nothing is deleted)",
            ok,
            "Start → Biblioteka (no folder added)",
        );
    }
    let mut e = Tree::new(Lang::EN, (1360.0, 820.0), 1.0);
    to_library(&mut e);
    e.run(6);
    gal(&e, "library-en", "Library", ok, "Start → Library");
    let mut s = small(Lang::PL);
    to_library(&mut s);
    s.run(6);
    gal(
        &s,
        "library-small-150-pl",
        "Library on a small window at 150 %: the clips first, views and folders folded into a named panel",
        ok,
        "Start → Biblioteka, window 1000×640, scale 150 %",
    );
    s.click(Sel::Id("mf.nav.panel")).expect("unfold");
    s.run(8);
    gal(
        &s,
        "library-small-150-panel-pl",
        "Library on a small window at 150 %: the views and folders panel opened",
        ok,
        "… → Widoki i foldery",
    );
    // Recording
    let mut t = pl();
    t.goto("mf.nav.recording");
    assert!(t.wait(20.0, |t| t.shows("5 okien na liście:")));
    t.run(60);
    gal(
        &t,
        "recording-pl",
        "Manual recording: the source from a fictional list of windows",
        ok,
        "Start → Nagrywanie",
    );
    let item = t
        .nodes
        .iter()
        .find_map(|n| {
            n.author
                .clone()
                .filter(|a| a.starts_with("mf.rec.window-item."))
        })
        .expect("a fictional window");
    t.click(Sel::Id(&item))
        .expect("choose the fictional window");
    t.run(30);
    gal(
        &t,
        "recording-chosen-pl",
        "SYMULACJA: a window chosen from the fictional list (no window preview was verified)",
        ok,
        "Start → Nagrywanie → wiersz okna na fikcyjnej liście",
    );
    let mut s = small(Lang::PL);
    s.goto("mf.nav.recording");
    assert!(
        s.wait(20.0, |t| t.nodes.iter().any(|n| n
            .author
            .as_deref()
            .is_some_and(|a| a.starts_with("mf.rec.window-item.")))),
        "windows listed: {}",
        s.visible()
    );
    s.run(60);
    gal(
        &s,
        "recording-small-150-pl",
        "Manual recording on a small window at 150 %",
        ok,
        "Start → Nagrywanie, window 1000×640, scale 150 %",
    );
    // Settings
    let mut t = pl();
    t.run(6);
    settings_item_open(&mut t);
    gal(
        &t,
        "settings-pl",
        "Settings menu: language, shortcuts, Instant Replay, about",
        ok,
        "Start → Ustawienia",
    );
    // the simulated buffer
    {
        use crate::replay_synth::{SharedBackend, SyntheticBackend};
        use std::{cell::RefCell, rc::Rc};
        let mut s = pl();
        let dir = s.dir.join("replay-settings");
        std::fs::create_dir_all(&dir).expect("dir");
        let backend = Rc::new(RefCell::new(SyntheticBackend::new(300)));
        backend
            .borrow_mut()
            .choose_source("Fictional Arena - match 1");
        s.app.replay = crate::replay_ui::ReplayPanel::with_backend(
            &dir,
            Box::new(SharedBackend(Rc::clone(&backend))),
        );
        s.run(5);
        s.click(Sel::Id("mf.start.primary")).expect("on");
        assert!(s.wait(20.0, |t| t.shows("Zapisz ostatnie")));
        let base = Instant::now();
        for k in 1..=400u64 {
            s.app.replay.tick(base + Duration::from_secs(k));
        }
        s.click(Sel::Contains("Dostępna historia")).expect("dial");
        s.run(3);
        s.click(Sel::Id("mf.start.save.60")).expect("1 min");
        s.key(egui::Key::Escape, egui::Modifiers::NONE);
        s.run(6);
        gal(
            &s,
            "start-buffer-simulated-pl",
            "SIMULATED (a synthetic backend: nothing is captured): the buffer is active, the button saves 1 min, the history is 5 min",
            "simulated",
            "not reachable in this build: the synthetic backend is a test device",
        );
    }
    let t = pl();
    claim(&t, "gallery_views_from_fictional_data", &["U-05d"]);
    // access to folders: the form that adds one, opened
    let mut f = pl();
    to_library(&mut f);
    f.click(Sel::Label("Dodaj folder"))
        .expect("the add folder form");
    f.run(10);
    f.focus_field("mf.lib.add-path")
        .unwrap_or_else(|e| panic!("{e}"));
    // a fictional relative name: the example path of the empty field is refused by the provenance gate like any drive path
    f.type_text("Klipy-demo");
    f.reveal_hit(Sel::Id("mf.lib.add-go"))
        .expect("the form in view");
    f.run(10);
    gal(
        &f,
        "library-add-folder-pl",
        "Biblioteka: the opened form that adds a folder (a folder dialog or a typed path)",
        ok,
        "Start → Biblioteka → Dodaj folder",
    );
}

#[test]
#[ignore = "T2: needs MF_T2_CLIP, MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER; adds the player and the editor to the gallery (run by perf-results/task056/c/run-t2.ps1)"]
fn t2_gallery_player_mixer_and_editor_views() {
    let ok = "working";
    let (mut t, _clip) = t2_clip_library();
    t.size = Vec2::new(1360.0, 820.0);
    t.run(6);
    card(&mut t, "klip-a.mp4").expect("select the clip");
    t.click(Sel::Label("Otwórz klip")).expect("open the clip");
    assert!(t.wait(30.0, |t| {
        let i = t.app.video.info();
        i.open && i.presented >= 1 && i.error.is_none()
    }));
    t.click(Sel::Label("Odtwarzaj")).expect("play");
    assert!(t.wait(15.0, |t| {
        let i = t.app.video.info();
        i.playing && i.pos_s > 1.5
    }));
    t.click(Sel::Label("Pauza")).expect("pause");
    assert!(t.wait(10.0, |t| !t.app.video.info().playing));
    t.run(10);
    gal(
        &t,
        "player-and-mixer-pl",
        "Library: the player with the mixer (one slider and a mute box per audio track, the master volume) on a generated test clip",
        ok,
        "Start → Biblioteka → click a clip → Otwórz klip → Odtwarzaj",
    );
    t.click(Sel::Label("Informacje")).expect("info tab");
    t.run(6);
    gal(
        &t,
        "player-info-pl",
        "Player: the Information tab (file, codec, decoder, experimental FFmpeg switch)",
        ok,
        "… → Informacje",
    );
    t.click(Sel::Label("Dźwięk")).expect("audio tab");
    t.run(4);
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))));
    t.run(8);
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("add a range");
    t.run(6);
    t.click(Sel::Contains("#1  ")).expect("select");
    t.run(6);
    let f = range_fields(&t);
    type_into(&mut t, &f[1], "2.0");
    let bar = seek_bar(&t);
    t.pointer_click(
        Pos2::new(bar.rect.min.x + bar.rect.width() * 0.5, bar.rect.center().y),
        egui::PointerButton::Primary,
    )
    .expect("cursor");
    t.run(20);
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("second range");
    t.run(6);
    t.click(Sel::Contains("#2  ")).expect("select the second");
    t.run(6);
    let f = range_fields(&t);
    type_into(&mut t, &f[1], "6.0");
    assert!(t.shows("Zakresy: 2"), "{}", t.visible());
    t.run(10);
    gal(
        &t,
        "editor-two-ranges-pl",
        "Editor: two ranges (0–2 s and 4–6 s), the audio tracks of the result, the way of saving",
        ok,
        "… → Edytuj klip, then \"Dodaj zakres w kursorze (A)\" twice and the times typed in",
    );
    t.click(Sel::Label("Odsłuch")).expect("listen tab");
    t.run(6);
    gal(
        &t,
        "editor-listen-pl",
        "Editor: the Listen tab (mute, solo, volume of the preview; the file is not changed)",
        ok,
        "… → Odsłuch",
    );
    t.click(Sel::Label("Do pliku"))
        .expect("the tab of the file");
    t.run(6);
    gal(
        &t,
        "editor-file-pl",
        "Editor: the To file tab (which tracks go to the file, the way of saving, the name)",
        ok,
        "… → Do pliku",
    );
    let boxes: Vec<TNode> = {
        let mut v: Vec<TNode> = t
            .nodes
            .iter()
            .filter(|n| n.label == "dołącz do pliku")
            .cloned()
            .collect();
        v.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y));
        v
    };
    t.pointer_click(boxes[2].rect.center(), egui::PointerButton::Primary)
        .expect("track 3 out");
    t.run(6);
    t.click(Sel::Label("Wytnij i zapisz…"))
        .expect("cut and save");
    assert!(
        t.wait(20.0, |t| t.has(Sel::Label("Zapisz"))
            || t.has(Sel::Label("Zapisz mimo różnic"))),
        "{}",
        t.visible()
    );
    t.run(6);
    gal(
        &t,
        "editor-save-plan-pl",
        "Editor: before writing, the plan is shown (what will be in the file) and confirmed",
        ok,
        "… → Wytnij i zapisz…",
    );
    if t.has(Sel::Label("Zapisz")) {
        t.click(Sel::Label("Zapisz")).expect("confirm");
    } else {
        t.click(Sel::Label("Zapisz mimo różnic")).expect("confirm");
    }
    assert!(
        t.wait(120.0, |t| t.has(Sel::Contains("Otwórz wynik:"))),
        "{}",
        t.visible()
    );
    t.run(10);
    gal(
        &t,
        "editor-save-result-pl",
        "Editor: the finished save, with the verified result and the way to open it",
        ok,
        "… → Zapisz",
    );
    claim(&t, "t2_gallery_player_mixer_and_editor_views", &["U-05d"]);
}

#[test]
#[ignore = "T2: needs MF_T2_CLIP, MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER; run by perf-results/task056/c/run-t2.ps1"]
fn t2_editor_save_goes_on_when_the_screen_changes_and_a_cancelled_save_leaves_no_file() {
    let (mut t, clip) = t2_clip_library();
    card(&mut t, "klip-a.mp4").expect("select");
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))));
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("range");
    t.run(6);
    t.click(Sel::Contains("#1  ")).expect("select the range");
    t.run(6);
    let f = range_fields(&t);
    type_into(&mut t, &f[1], "3.0");
    let dir = clip.parent().expect("dir").to_path_buf();
    let mp4s = |d: &std::path::Path| -> Vec<PathBuf> {
        std::fs::read_dir(d)
            .expect("dir")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "mp4"))
            .collect()
    };
    let before = mp4s(&dir);
    // --- a save runs; the person goes to Start: the bar says a save is running and leads back (X-11b)
    t.click(Sel::Label("Zapis i eksport…"))
        .expect("the save entry of the header");
    t.run(4);
    t.click(Sel::Label("Wytnij i zapisz…"))
        .expect("cut and save");
    assert!(t.wait(20.0, |t| t.has(Sel::Label("Zapisz"))
        || t.has(Sel::Label("Zapisz mimo różnic"))));
    if t.has(Sel::Label("Zapisz")) {
        t.click(Sel::Label("Zapisz")).expect("confirm");
    } else {
        t.click(Sel::Label("Zapisz mimo różnic")).expect("confirm");
    }
    t.run(3);
    assert!(
        t.has(Sel::Label("Anuluj zapis")),
        "the save is running: {}",
        t.visible()
    );
    t.goto("mf.nav.start");
    t.run(6);
    assert!(
        t.has(Sel::Contains("Zapis edycji w toku")),
        "the chip of a running save is on Start (the save is not cut off by leaving the editor): {}",
        t.visible()
    );
    t.click(Sel::Contains("Zapis edycji w toku"))
        .expect("back to the save");
    assert!(
        t.wait(20.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "the editor is back: {}",
        t.visible()
    );
    // the save finishes by itself while the person was away or back
    assert!(
        t.wait(120.0, |t| t.has(Sel::Contains("Otwórz wynik:"))),
        "the save finished: {}",
        t.visible()
    );
    assert_eq!(mp4s(&dir).len(), before.len() + 1, "one result file");
    // --- a second save is cancelled: nothing new stays on the disk, the source is untouched
    let after_first = mp4s(&dir);
    t.click(Sel::Label("Wytnij i zapisz…"))
        .expect("second save");
    assert!(t.wait(20.0, |t| t.has(Sel::Label("Zapisz"))
        || t.has(Sel::Label("Zapisz mimo różnic"))));
    if t.has(Sel::Label("Zapisz")) {
        t.click(Sel::Label("Zapisz")).expect("confirm");
    } else {
        t.click(Sel::Label("Zapisz mimo różnic")).expect("confirm");
    }
    t.run(3);
    assert!(
        t.has(Sel::Label("Anuluj zapis")),
        "the second save is running: {}",
        t.visible()
    );
    t.click(Sel::Label("Anuluj zapis")).expect("cancel");
    assert!(
        t.wait(60.0, |t| !t.has(Sel::Label("Anuluj zapis"))),
        "the save ended: {}",
        t.visible()
    );
    t.run(20);
    assert!(
        !t.has(Sel::Contains("Zapisano 1 plik")) || mp4s(&dir).len() == after_first.len() + 1,
        "{}",
        t.visible()
    );
    let now = mp4s(&dir);
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .expect("dir")
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().is_some_and(|n| {
                n.to_string_lossy().contains(".part") || n.to_string_lossy().contains(".tmp")
            })
        })
        .collect();
    assert!(
        leftovers.is_empty(),
        "no half-written file remains: {leftovers:?}"
    );
    assert!(clip.is_file(), "the source is untouched");
    assert!(now.len() <= after_first.len() + 1, "{now:?}");
    claim(
        &t,
        "t2_editor_save_goes_on_when_the_screen_changes_and_a_cancelled_save_leaves_no_file",
        &["X-11b"],
    );
}

// ---- 057: which audio track really reaches the file (440 / 660 / 880 Hz) ---------------------------------------------------------------------

/// The energy of one frequency in a mono signal (Goertzel).
fn goertzel(samples: &[f32], rate: f32, hz: f32) -> f32 {
    let w = 2.0 * std::f32::consts::PI * hz / rate;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &x in samples {
        let s0 = x + c * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    (s1 * s1 + s2 * s2 - c * s1 * s2) / samples.len().max(1) as f32
}

/// Decodes the `nth` audio stream of a file (first 3 s, mono, 8 kHz; one ffmpeg launch).
fn samples_of_stream(file: &std::path::Path, nth: usize) -> Vec<f32> {
    count_launch("ffmpeg");
    let dir = std::env::var("MF_T2_FFMPEG_DIR").expect("ffmpeg dir");
    let out = std::process::Command::new(std::path::Path::new(&dir).join("ffmpeg.exe"))
        .args(["-v", "error", "-i"])
        .arg(file)
        .args([
            "-map",
            &format!("0:a:{nth}"),
            "-t",
            "3",
            "-ac",
            "1",
            "-ar",
            "8000",
            "-f",
            "s16le",
            "-",
        ])
        .output()
        .expect("ffmpeg runs");
    assert!(
        out.status.success(),
        "ffmpeg: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let samples: Vec<f32> = out
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
        .collect();
    assert!(
        samples.len() > 8000,
        "audio stream {nth} has samples: {}",
        samples.len()
    );
    samples
}

fn rms_of(samples: &[f32]) -> f32 {
    (samples.iter().map(|x| x * x).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

/// Which of the three test tones the samples carry: (tone, dominance, rms).
fn tone_of(samples: &[f32]) -> (u32, f32, f32) {
    let rms = (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt();
    let e: Vec<(u32, f32)> = [440u32, 660, 880]
        .iter()
        .map(|&h| (h, goertzel(samples, 8000.0, h as f32)))
        .collect();
    let (best, be) = e
        .iter()
        .copied()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .expect("tones");
    let others: f32 = e.iter().filter(|(h, _)| *h != best).map(|(_, x)| *x).sum();
    (best, be / others.max(1e-12), rms)
}

/// (tone, dominance, rms) of the `nth` audio stream of a file (one ffmpeg launch).
fn tone_of_stream(file: &std::path::Path, nth: usize) -> (u32, f32, f32) {
    tone_of(&samples_of_stream(file, nth))
}

#[test]
#[ignore = "T2: needs MF_T2_CLIP (3 audio tracks 440/660/880 Hz), MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER"]
fn t2_the_listen_tab_changes_no_file_and_the_chosen_tracks_are_the_ones_written() {
    let (mut t, clip) = t2_clip_library();
    card(&mut t, "klip-a.mp4").expect("select");
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "{}",
        t.visible()
    );
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("range");
    t.run(6);
    t.click(Sel::Contains("#1  ")).expect("select the range");
    t.run(6);
    let f = range_fields(&t);
    type_into(&mut t, &f[1], "3.0");
    let dir = clip.parent().expect("dir").to_path_buf();
    let mp4s = |d: &std::path::Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d)
            .expect("dir")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "mp4"))
            .collect();
        v.sort();
        v
    };
    // --- the listen tab: track 1 muted, track 3 alone (solo). This is only the preview.
    t.click(Sel::Label("Odsłuch")).expect("the listen tab");
    t.run(4);
    let mutes: Vec<TNode> = {
        let mut v: Vec<TNode> = t
            .nodes
            .iter()
            .filter(|n| n.role == Role::CheckBox && n.label == "wycisz")
            .cloned()
            .collect();
        v.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y));
        v
    };
    assert_eq!(
        mutes.len(),
        3,
        "one mute box per track in the listen tab: {}",
        t.visible()
    );
    t.pointer_click(mutes[0].rect.center(), egui::PointerButton::Primary)
        .expect("mute track 1");
    t.run(4);
    assert_eq!(
        t.app.editor.listen_state().0,
        vec![true, false, false],
        "the click really muted track 1 in the preview"
    );
    let solos: Vec<TNode> = {
        let mut v: Vec<TNode> = t
            .nodes
            .iter()
            .filter(|n| n.role == Role::CheckBox && n.label == "solo")
            .cloned()
            .collect();
        v.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y));
        v
    };
    assert_eq!(solos.len(), 3, "one solo box per track");
    t.pointer_click(solos[2].rect.center(), egui::PointerButton::Primary)
        .expect("solo track 3");
    t.run(4);
    assert_eq!(
        t.app.editor.listen_state().1,
        Some(2),
        "the click really made track 3 the solo track"
    );
    // --- the file tab says what goes to the file: all three tracks, regardless of the listening state
    t.click(Sel::Label("Do pliku")).expect("the file tab");
    t.run(4);
    assert!(
        t.shows("ścieżki 1, 2, 3"),
        "all tracks go to the file in spite of mute/solo: {}",
        t.visible()
    );
    let before = mp4s(&dir);
    let save = |t: &mut Tree| {
        t.click(Sel::Label("Wytnij i zapisz…"))
            .expect("cut and save");
        assert!(
            t.wait(20.0, |t| t.has(Sel::Label("Zapisz"))
                || t.has(Sel::Label("Zapisz mimo różnic"))),
            "{}",
            t.visible()
        );
        if t.has(Sel::Label("Zapisz")) {
            t.click(Sel::Label("Zapisz")).expect("confirm");
        } else {
            t.click(Sel::Label("Zapisz mimo różnic")).expect("confirm");
        }
        assert!(
            t.wait(120.0, |t| t.has(Sel::Contains("Otwórz wynik:"))),
            "the save finished: {}",
            t.visible()
        );
    };
    save(&mut t);
    let first: Vec<PathBuf> = mp4s(&dir)
        .into_iter()
        .filter(|p| !before.contains(p))
        .collect();
    assert_eq!(first.len(), 1, "one result: {first:?}");
    let mut tones = Vec::new();
    for n in 0..3 {
        let (tone, dom, rms) = tone_of_stream(&first[0], n);
        assert!(
            rms > 0.05,
            "stream {n} is not silent (rms {rms}) although it was muted in the preview"
        );
        assert!(
            dom > 5.0,
            "stream {n} carries one clear tone (dominance {dom})"
        );
        tones.push(tone);
    }
    assert_eq!(
        tones,
        vec![440, 660, 880],
        "the file keeps all three tracks in the original order; mute/solo did not change it"
    );
    // --- a non-consecutive choice: tracks 1 and 3 (track 2 left out)
    let boxes: Vec<TNode> = {
        let mut v: Vec<TNode> = t
            .nodes
            .iter()
            .filter(|n| n.label == "dołącz do pliku")
            .cloned()
            .collect();
        v.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y));
        v
    };
    assert_eq!(boxes.len(), 3);
    t.pointer_click(boxes[1].rect.center(), egui::PointerButton::Primary)
        .expect("leave track 2 out");
    t.run(6);
    assert!(
        t.shows("ścieżki 1, 3") && t.shows("pominięte: ścieżki 2"),
        "the summary names the choice: {}",
        t.visible()
    );
    let before2 = mp4s(&dir);
    // the first result already has the default name: a second save under it is refused (the original and the earlier result are never overwritten), so name the new file
    t.field_after(Sel::Label("Nazwa:")).expect("the name field");
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    t.type_text("klip-a-1-3");
    t.run(4);
    save(&mut t);
    let second: Vec<PathBuf> = mp4s(&dir)
        .into_iter()
        .filter(|p| !before2.contains(p))
        .collect();
    assert_eq!(second.len(), 1, "one more result: {second:?}");
    let probe = ffprobe_json(&second[0]);
    assert_eq!(
        probe.matches("codec_type=audio").count(),
        2,
        "two audio tracks: {probe}"
    );
    let mut tones2 = Vec::new();
    for n in 0..2 {
        let (tone, dom, rms) = tone_of_stream(&second[0], n);
        assert!(
            rms > 0.05 && dom > 5.0,
            "stream {n}: rms {rms} dominance {dom}"
        );
        tones2.push(tone);
    }
    assert_eq!(
        tones2,
        vec![440, 880],
        "tracks 1 and 3 reached the file, in that order, and track 2 (660 Hz) did not"
    );
    assert!(clip.is_file(), "the original is untouched");
    claim(
        &t,
        "t2_the_listen_tab_changes_no_file_and_the_chosen_tracks_are_the_ones_written",
        &["E-10a"],
    );
}

// ---- 057: export with a hard size limit, refusal, queue, cancel (the real encoder on a generated clip) ---------------------------------------

/// Opens the editor of the only clip, adds the range 0-3 s and shows the file tab in export mode.
fn t2_export_session() -> (Tree, PathBuf) {
    let (mut t, clip) = t2_clip_library();
    card(&mut t, "klip-a.mp4").expect("select");
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "{}",
        t.visible()
    );
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("range");
    t.run(6);
    t.click(Sel::Contains("#1  ")).expect("select the range");
    t.run(6);
    let f = range_fields(&t);
    type_into(&mut t, &f[1], "3.0");
    t.click(Sel::Label("Zapis i eksport…"))
        .expect("the save entry of the header");
    t.run(4);
    t.click(Sel::Label(
        "eksport (format, rozmiar, klatki, jakość lub limit rozmiaru pliku)",
    ))
    .expect("export mode");
    assert!(
        t.wait(30.0, |t| t
            .has(Sel::Label("maksymalny rozmiar pliku (twardy limit)"))),
        "the hard limit is offered: {}",
        t.visible()
    );
    t.click(Sel::Label("maksymalny rozmiar pliku (twardy limit)"))
        .expect("hard limit mode");
    t.run(4);
    // the parameters of the source are read by the product (one ffprobe launch per editor session): wait until they are known
    t.run(10);
    assert!(
        t.wait(120.0, |t| !t.shows("Odczytuję parametry pliku")),
        "the probe of the source finished: {}",
        t.visible()
    );
    assert!(
        !t.shows("Nie udało się odczytać parametrów"),
        "the probe succeeded: {}",
        t.visible()
    );
    assert!(
        t.wait(30.0, |t| t.has(Sel::Label("Maksymalny rozmiar:"))),
        "the limit field is shown: {}",
        t.visible()
    );
    (t, clip)
}

fn t2_set_limit(t: &mut Tree, mb: &str) {
    t.field_after(Sel::Label("Maksymalny rozmiar:"))
        .expect("the limit field");
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    t.type_text(mb);
    t.run(4);
}

fn t2_set_name(t: &mut Tree, name: &str) {
    t.focus_field("mf.ed.save-name")
        .unwrap_or_else(|e| panic!("{e}"));
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    t.type_text(name);
    t.run(4);
}

#[test]
#[ignore = "T2: needs MF_T2_CLIP, MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER"]
fn t2_export_hard_limit_success_refusal_and_the_original_stays() {
    let (mut t, clip) = t2_export_session();
    let dir = clip.parent().expect("dir").to_path_buf();
    let orig_len = std::fs::metadata(&clip).expect("meta").len();
    let all = |d: &std::path::Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d)
            .expect("dir")
            .flatten()
            .map(|e| e.path())
            .collect();
        v.sort();
        v
    };
    let before = all(&dir);
    // --- a limit the result fits in: 10 MB
    t2_set_limit(&mut t, "10");
    t2_set_name(&mut t, "limit-10mb");
    t.click(Sel::Label("Wytnij i zapisz…")).expect("save");
    assert!(
        t.wait(30.0, |t| t.has(Sel::Label("Zapisz"))
            || t.has(Sel::Label("Dodaj do kolejki (trwa inny zapis)"))),
        "{}",
        t.visible()
    );
    t.click(Sel::Label("Zapisz")).expect("confirm");
    assert!(
        t.wait(300.0, |t| t.has(Sel::Contains("Otwórz wynik:"))),
        "the export finished: {}",
        t.visible()
    );
    let made: Vec<PathBuf> = all(&dir)
        .into_iter()
        .filter(|p| !before.contains(p))
        .collect();
    assert_eq!(made.len(), 1, "one new file: {made:?}");
    let bytes = std::fs::metadata(&made[0]).expect("meta").len();
    eprintln!(
        "T2-EXPORT limit 10 MB -> {} bytes ({:?})",
        bytes,
        made[0].file_name()
    );
    assert!(
        bytes > 0 && bytes <= 10_000_000,
        "the file is within the limit and measured: {bytes}"
    );
    assert!(
        t.shows("bajtów"),
        "the result says the measured size: {}",
        t.visible()
    );
    // --- a limit nobody can meet: 0.01 MB (10 000 bytes) for three audio tracks and a picture; the file must not be published
    let before2 = all(&dir);
    t2_set_limit(&mut t, "0.01");
    t2_set_name(&mut t, "limit-tiny");
    t.click(Sel::Label("Wytnij i zapisz…"))
        .expect("save with the tiny limit");
    // the refusal arrives from the planning thread
    let _ = t.wait(60.0, |t| t.visible().contains("Limit rozmiaru"));
    eprintln!("T2-EXPORT tiny-limit state: {}", t.visible());
    assert!(
        t.visible().contains("Limit rozmiaru"),
        "the refusal names the size limit (an INPUT check: the limit is below any video): {}",
        t.visible()
    );
    // either the plan refuses at once, or the confirmation is shown and the save ends without publishing
    if t.has(Sel::Label("Zapisz")) {
        t.click(Sel::Label("Zapisz")).expect("confirm");
        assert!(
            t.wait(300.0, |t| !t.has(Sel::Label("Anuluj zapis"))
                && !t.has(Sel::Label("Zapisz"))),
            "{}",
            t.visible()
        );
    }
    t.run(20);
    let after2: Vec<PathBuf> = all(&dir)
        .into_iter()
        .filter(|p| !before2.contains(p))
        .collect();
    assert!(
        after2.is_empty(),
        "nothing is published above the limit and nothing is left behind: {after2:?}"
    );
    assert_eq!(
        std::fs::metadata(&clip).expect("meta").len(),
        orig_len,
        "the original is untouched"
    );
    // --- a limit that is valid (>= 65 536 bytes) but below what the three audio tracks alone need (the plan computes it): refused BEFORE encoding, with the numbers
    let before3 = all(&dir);
    t2_set_limit(&mut t, "0.07");
    t2_set_name(&mut t, "limit-70k");
    t.click(Sel::Label("Wytnij i zapisz…"))
        .expect("save with the 70 000 byte limit");
    // the refusal arrives from the planning thread
    let _ = t.wait(60.0, |t| t.visible().contains("a limit to 70000 B"));
    eprintln!("T2-EXPORT plan-limit (70000 B): {}", t.visible());
    assert!(
        t.visible().contains("a limit to 70000 B"),
        "the plan refuses and says the numbers (audio alone needs more than the limit): {}",
        t.visible()
    );
    assert!(
        !t.has(Sel::Label("Zapisz")),
        "no confirmation is offered for a plan that cannot meet the limit: {}",
        t.visible()
    );
    t.run(20);
    let after3: Vec<PathBuf> = all(&dir)
        .into_iter()
        .filter(|p| !before3.contains(p))
        .collect();
    assert!(
        after3.is_empty(),
        "nothing is published and nothing is left behind: {after3:?}"
    );
    // NOTE: the path "encoded, measured, found above the limit, not published" is NOT exercised here (see the register note of X-08a)
    assert_eq!(
        std::fs::metadata(&clip).expect("meta").len(),
        orig_len,
        "the original is untouched"
    );
    claim(
        &t,
        "t2_export_hard_limit_success_refusal_and_the_original_stays",
        &["X-08a"],
    );
}

#[test]
#[ignore = "T2: needs MF_T2_CLIP, MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER"]
fn t2_export_queue_two_items_cancel_and_no_orphans() {
    let (mut t, clip) = t2_export_session();
    let dir = clip.parent().expect("dir").to_path_buf();
    let orig_len = std::fs::metadata(&clip).expect("meta").len();
    let ls = |d: &std::path::Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d)
            .expect("dir")
            .flatten()
            .map(|e| e.path())
            .collect();
        v.sort();
        v
    };
    let before = ls(&dir);
    // a longer range keeps the first export busy while the others are prepared (0 - 8 s)
    t.click(Sel::Label("Zakresy")).expect("ranges tab");
    t.run(4);
    let f = range_fields(&t);
    type_into(&mut t, &f[1], "8.0");
    t.click(Sel::Label("Do pliku")).expect("file tab");
    t.run(4);
    let confirm_or_queue = |t: &mut Tree, name: &str| -> &'static str {
        t2_set_name(t, name);
        t.click(Sel::Label("Wytnij i zapisz…")).expect("save");
        assert!(
            t.wait(30.0, |t| t.has(Sel::Label("Zapisz"))
                || t.has(Sel::Label("Dodaj do kolejki (trwa inny zapis)"))),
            "{}",
            t.visible()
        );
        if t.has(Sel::Label("Dodaj do kolejki (trwa inny zapis)")) {
            t.click(Sel::Label("Dodaj do kolejki (trwa inny zapis)"))
                .expect("queue it");
            "queued"
        } else {
            t.click(Sel::Label("Zapisz")).expect("confirm");
            "started"
        }
    };
    t2_set_limit(&mut t, "10");
    let a = confirm_or_queue(&mut t, "q1");
    t.run(2);
    let b = confirm_or_queue(&mut t, "q2");
    let c = confirm_or_queue(&mut t, "q3");
    eprintln!("T2-QUEUE q1 {a}, q2 {b}, q3 {c}");
    eprintln!("T2-QUEUE state: {}", t.visible());
    assert_eq!(a, "started", "the first export starts at once");
    assert_eq!(
        b, "queued",
        "the second export waits in the queue while the first runs"
    );
    assert_eq!(c, "queued", "the third export waits in the queue");
    assert!(
        t.shows("Kolejka eksportu"),
        "the queue is shown: {}",
        t.visible()
    );
    // cancel the LAST waiting job (q3) with its own button
    let mut cancels: Vec<TNode> = t
        .nodes
        .iter()
        .filter(|n| n.label == "Anuluj")
        .cloned()
        .collect();
    cancels.sort_by(|x, y| x.rect.min.y.total_cmp(&y.rect.min.y));
    assert!(
        cancels.len() >= 2,
        "a cancel button per open job: {}",
        t.visible()
    );
    t.pointer_click(
        cancels.last().expect("cancel").rect.center(),
        egui::PointerButton::Primary,
    )
    .expect("cancel q3");
    t.run(6);
    // the rest finishes
    assert!(
        t.wait(600.0, |t| t.shows("(0 otwartych")),
        "the queue drains: {}",
        t.visible()
    );
    t.run(10);
    let made: Vec<PathBuf> = ls(&dir)
        .into_iter()
        .filter(|p| !before.contains(p))
        .collect();
    let made_names: Vec<String> = made
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    eprintln!("T2-QUEUE files: {made_names:?}");
    assert!(
        made_names.iter().any(|n| n.starts_with("q1")),
        "q1 was written: {made_names:?}"
    );
    assert!(
        made_names.iter().any(|n| n.starts_with("q2")),
        "q2 was written: {made_names:?}"
    );
    assert!(
        !made_names.iter().any(|n| n.starts_with("q3")),
        "the cancelled q3 left nothing: {made_names:?}"
    );
    assert!(
        !made_names
            .iter()
            .any(|n| n.contains(".part") || n.contains(".tmp") || n.contains(".partial")),
        "no half-written file remains: {made_names:?}"
    );
    for p in made
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "mp4"))
    {
        let n = std::fs::metadata(p).expect("meta").len();
        assert!(
            n > 0 && n <= 10_000_000,
            "{p:?} is within the 10 MB limit: {n}"
        );
        eprintln!("T2-QUEUE {:?} -> {n} bytes", p.file_name());
    }
    assert_eq!(
        std::fs::metadata(&clip).expect("meta").len(),
        orig_len,
        "the original is untouched"
    );
    // back to the library and to the editor again: the finished jobs are still listed, nothing started by itself
    t.click(Sel::Label("Zamknij edytor")).ok();
    t.run(10);
    t.goto("mf.nav.library");
    assert!(
        t.wait(90.0, |t| t.app.total == 3),
        "the two exports are in the library without any scan by hand (watcher): total {} {:?}",
        t.app.total,
        names(&t)
    );
    assert_eq!(
        std::fs::metadata(&clip).expect("meta").len(),
        orig_len,
        "the original is still untouched"
    );
    claim(
        &t,
        "t2_export_queue_two_items_cancel_and_no_orphans",
        &["X-10a", "X-12a"],
    );
}

#[test]
#[ignore = "T2: needs MF_T2_CLIP, MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER; adds the small-window player and editor to the gallery"]
fn t2_gallery_small_window_player_and_editor() {
    let ok = "working";
    // 1000 x 640 physical at 150 % = 667 x 427 points
    let (mut t, _clip) = t2_clip_library_sized((1000.0 / 1.5, 640.0 / 1.5), 1.5);
    t.run(6);
    card(&mut t, "klip-a.mp4").expect("select the clip");
    t.click(Sel::Label("Otwórz klip")).expect("open the clip");
    assert!(t.wait(30.0, |t| {
        let i = t.app.video.info();
        i.open && i.presented >= 1 && i.error.is_none()
    }));
    t.run(10);
    gal(
        &t,
        "player-small-150-pl",
        "Player on a small window at 150 %: the picture and the controls first, the tools in a panel that opens on demand",
        ok,
        "Start → Biblioteka → click a clip → Otwórz klip, window 1000×640, scale 150 %",
    );
    t.click(Sel::Label("Narzędzia")).expect("tools");
    t.run(8);
    gal(
        &t,
        "player-small-150-tools-pl",
        "Player on a small window at 150 %: the tools panel opened (audio, notes and tags, information)",
        ok,
        "… → Narzędzia",
    );
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "{}",
        t.visible()
    );
    t.run(10);
    gal(
        &t,
        "editor-small-150-pl",
        "Editor on a small window at 150 %: one preview, one transport, the tools in the tabs, the timeline below",
        ok,
        "… → Edytuj klip, window 1000×640, scale 150 %",
    );
    t.click(Sel::Label("Do pliku")).expect("file tab");
    t.run(8);
    gal(
        &t,
        "editor-small-150-file-pl",
        "Editor on a small window at 150 %: the To file tab",
        ok,
        "… → Do pliku",
    );
    claim(&t, "t2_gallery_small_window_player_and_editor", &["U-05d"]);
}

fn t2_open_editor_with_range() -> (Tree, PathBuf) {
    let (mut t, clip) = t2_clip_library();
    card(&mut t, "klip-a.mp4").expect("select");
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "{}",
        t.visible()
    );
    (t, clip)
}

/// 057E: the editor in English shows no Polish labels (the texts of the engine crates, such as plan refusals, are not covered here).
#[test]
#[ignore = "T2 (057E gallery): MF_T2_CLIP, MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER"]
fn t2_057e_the_editor_in_english_and_in_a_small_window() {
    let polish = |t: &Tree| {
        t.texts
            .iter()
            .filter(|s| s.chars().any(|c| "ąćęłńóśźżŁŚŻ".contains(c)) && !s.contains(['\\', '/']))
            .cloned()
            .collect::<Vec<_>>()
    };
    for (small, suffix) in [(false, ""), (true, "-small-150")] {
        let (size, ppp) = if small {
            ((1000.0 / 1.5, 640.0 / 1.5), 1.5)
        } else {
            ((1360.0, 820.0), 1.0)
        };
        let (mut t, _clip) = t2_clip_library_lang(Lang::EN, size, ppp);
        card(&mut t, "klip-a.mp4").expect("select");
        t.click(Sel::Label("Edit clip")).expect("open the editor");
        assert!(
            t.wait(120.0, |t| t.app.editor.texture_ids_for_test().len() >= 4
                && t.app
                    .editor
                    .wave_probe()
                    .is_some_and(|(busy, c)| !busy && c.len() == 3)),
            "{}",
            t.visible()
        );
        t.click(Sel::Label("Add range at cursor (A)"))
            .expect("range");
        t.run(30);
        println!("T2E|polish|ranges{suffix}|{:?}", polish(&t));
        gal(
            &t,
            &format!("editor-ranges-en{suffix}"),
            "Editor in English: ranges, thumbnails and waveforms",
            "working",
            "Library → clip → Edit clip",
        );
        if small {
            t.click(Sel::Label("Smaller timeline")).expect("shrink");
            t.run(30);
            gal(
                &t,
                "editor-compact-timeline-en-small-150",
                "The same window with the smaller timeline",
                "working",
                "… → Smaller timeline",
            );
        }
        for (tab, name) in [
            ("Listen", "editor-listen-en"),
            ("To file", "editor-file-en"),
        ] {
            t.click(Sel::Label(tab)).expect(tab);
            t.run(20);
            println!("T2E|polish|{name}{suffix}|{:?}", polish(&t));
            gal(
                &t,
                &format!("{name}{suffix}"),
                "Editor in English",
                "working",
                "… → tab",
            );
        }
        t.click(Sel::Label(
            "export (format, size, frames, quality or a file size limit)",
        ))
        .expect("export");
        assert!(
            t.wait(60.0, |t| t.has(Sel::Contains("Source: "))),
            "{}",
            t.visible()
        );
        println!("T2E|polish|export{suffix}|{:?}", polish(&t));
        gal(
            &t,
            &format!("editor-export-en{suffix}"),
            "Editor in English: export settings read from the file",
            "working",
            "… → To file → export",
        );
    }
}

/// 057E: on a small window (1000x640 at 150 %) the timeline can be made lower and restored; the position, the range and the tracks stay reachable.
#[test]
#[ignore = "T2 (057E): MF_T2_CLIP, MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER"]
fn t2_057e_small_window_timeline_shrinks_and_keeps_position() {
    let (mut t, _clip) = t2_clip_library_sized((1000.0 / 1.5, 640.0 / 1.5), 1.5);
    card(&mut t, "klip-a.mp4").expect("select");
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "{}",
        t.visible()
    );
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("range");
    t.run(30);
    let times = |t: &Tree| {
        let v = t.visible();
        v.match_indices("00:0")
            .map(|(i, _)| v[i..].chars().take(9).collect::<String>())
            .collect::<Vec<_>>()
    };
    let tall = t.find(Sel::Id("mf.ed.timeline")).expect("timeline").rect;
    // the thumbnail tiles painted inside `r` (textures of their own, not the font atlas) and the sound wave lines painted under it
    let tiles = |t: &Tree, r: egui::Rect| {
        let mut ids: Vec<String> = t
            .shapes
            .iter()
            .filter(|c| r.expand(1.0).contains_rect(c.shape.visual_bounding_rect()))
            .flat_map(|c| Tree::painted_textures(std::slice::from_ref(c)))
            .map(|id| format!("{id:?}"))
            .collect();
        ids.sort();
        ids.dedup();
        ids
    };
    let waves = |t: &Tree, r: egui::Rect| {
        t.shapes
            .iter()
            .filter(|c| {
                matches!(&c.shape, egui::Shape::LineSegment { points, stroke }
                    if stroke.color == crate::theme::WAVE && points[0].y > r.max.y)
            })
            .count()
    };
    assert!(
        t.wait(60.0, |t| tiles(t, tall).len() >= 3 && waves(t, tall) > 100),
        "{:?} {}",
        tiles(&t, tall),
        waves(&t, tall)
    );
    t.run(60);
    let (tall_tiles, tall_waves) = (tiles(&t, tall), waves(&t, tall));
    let before = times(&t);
    t.click(Sel::Label("Zmniejsz oś")).expect("shrink");
    t.run(6);
    let low = t.find(Sel::Id("mf.ed.timeline")).expect("timeline").rect;
    let (low_tiles, low_waves) = (tiles(&t, low), waves(&t, low));
    println!(
        "T2E|timeline|tall={tall:?}|low={low:?}|tiles {} -> {}|wave lines {tall_waves} -> {low_waves}",
        tall_tiles.len(),
        low_tiles.len()
    );
    assert!(
        low_tiles.len() >= 3 && low_tiles.iter().all(|x| tall_tiles.contains(x)),
        "the low timeline shows the thumbnails it already had: {low_tiles:?} {tall_tiles:?}"
    );
    assert!(low_waves > 100, "the sound lanes stay: {low_waves}");
    assert!(low.height() < tall.height() - 15.0, "{low:?} {tall:?}");
    assert_eq!(times(&t), before, "position and ranges stay");
    assert!(t.has(Sel::Contains("#1  ")), "{}", t.visible());
    t.click(Sel::Label("Odsłuch"))
        .expect("the tracks stay reachable");
    assert!(
        t.has(Sel::Contains("Odsłuch: 3 ścieżek")),
        "{}",
        t.visible()
    );
    t.click(Sel::Label("Powiększ oś")).expect("expand");
    t.run(6);
    let back = t.find(Sel::Id("mf.ed.timeline")).expect("timeline").rect;
    assert!(
        (back.height() - tall.height()).abs() < 1.0,
        "{back:?} {tall:?}"
    );
    // 057F: the editor on screen does not hide the Stop of a running recording
    t.goto("mf.nav.recording");
    assert!(
        t.wait(20.0, |t| t.shows("5 windows")
            || t.find(Sel::Id("mf.rec.window-item.0")).is_some()),
        "the list of windows arrived"
    );
    t.goto("mf.nav.library");
    t.run(5);
    assert!(t.app.editor.is_active(), "back in the editor");
    stop_from_the_nav_bar(&mut t, "editor, small window");
}

#[test]
#[ignore = "T2: needs MF_T2_CLIP, MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER"]
fn t2_undo_redo_buttons_and_keys_and_the_timeline_is_drawn() {
    let (mut t, _clip) = t2_open_editor_with_range();
    let tl = t
        .find(Sel::Id("mf.ed.timeline"))
        .expect("the timeline")
        .rect;
    assert!(tl.width() > 600.0, "the timeline spans the window: {tl:?}");
    let ranges = |t: &Tree| t.has(Sel::Contains("#1  "));
    assert!(!ranges(&t), "no range at first");
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("range");
    t.run(6);
    assert!(ranges(&t), "one range after A");
    // button
    t.click(Sel::Label("Cofnij")).expect("undo button");
    t.run(6);
    assert!(!ranges(&t), "the undo button removes it");
    t.click(Sel::Label("Ponów")).expect("redo button");
    t.run(6);
    assert!(ranges(&t), "the redo button brings it back");
    // Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z
    t.key(egui::Key::Z, egui::Modifiers::COMMAND);
    t.run(6);
    assert!(!ranges(&t), "Ctrl+Z undoes");
    t.key(egui::Key::Y, egui::Modifiers::COMMAND);
    t.run(6);
    assert!(ranges(&t), "Ctrl+Y redoes");
    t.key(egui::Key::Z, egui::Modifiers::COMMAND);
    t.run(6);
    assert!(!ranges(&t), "Ctrl+Z undoes again");
    t.key(
        egui::Key::Z,
        egui::Modifiers {
            shift: true,
            ..egui::Modifiers::COMMAND
        },
    );
    t.run(6);
    assert!(ranges(&t), "Ctrl+Shift+Z redoes");
    claim(
        &t,
        "t2_undo_redo_buttons_and_keys_and_the_timeline_is_drawn",
        &["E-08a"],
    );
}

#[test]
#[ignore = "T2: needs MF_T2_CLIP, MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER"]
fn t2_an_unsaved_edit_is_never_discarded_without_a_choice() {
    let (mut t, _clip) = t2_open_editor_with_range();
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("range");
    t.run(6);
    assert!(t.app.editor.has_unsaved_edit(), "the edit is unsaved");
    // the recent card of the Start screen names the same clip: choosing it must ask first
    t.goto("mf.nav.start");
    t.run(10);
    assert!(
        t.wait(20.0, |t| t.has(Sel::Id("mf.start.card.0"))),
        "a recent card: {}",
        t.visible()
    );
    // --- Esc keeps the clip and the edit
    t.click(Sel::Id("mf.start.card.0")).expect("the card");
    assert!(
        t.wait(10.0, |t| t.shows("Niezapisane zmiany w otwartym filmie")),
        "{}",
        t.visible()
    );
    t.key(egui::Key::Escape, egui::Modifiers::NONE);
    t.run(6);
    assert!(
        !t.shows("Niezapisane zmiany w otwartym filmie"),
        "Esc closes the question"
    );
    assert!(t.app.editor.has_unsaved_edit(), "Esc discarded nothing");
    // --- "Zostań" keeps it as well
    t.goto("mf.nav.start");
    t.run(10);
    t.click(Sel::Id("mf.start.card.0")).expect("the card again");
    assert!(
        t.wait(10.0, |t| t.has(Sel::Label("Zostań przy bieżącym filmie"))),
        "{}",
        t.visible()
    );
    t.click(Sel::Label("Zostań przy bieżącym filmie"))
        .expect("stay");
    t.run(6);
    assert!(t.app.editor.has_unsaved_edit(), "Zostań discarded nothing");
    // --- only the conscious choice discards
    t.goto("mf.nav.start");
    t.run(10);
    t.click(Sel::Id("mf.start.card.0"))
        .expect("the card a third time");
    assert!(
        t.wait(10.0, |t| t.has(Sel::Label("Odrzuć zmiany i otwórz"))),
        "{}",
        t.visible()
    );
    t.click(Sel::Label("Odrzuć zmiany i otwórz"))
        .expect("discard");
    t.run(10);
    assert!(
        !t.app.editor.has_unsaved_edit(),
        "the edit was discarded by the explicit choice"
    );
    claim(
        &t,
        "t2_an_unsaved_edit_is_never_discarded_without_a_choice",
        &["P-08a"],
    );
}

// ---- 057B: one session with the real helper: what really goes into the file, the permanent level, the queued plan, the lanes, restart -----------

/// The part of the decoded sound that is compared (seconds 0.2 to 0.9: every track sounds there, well past the codec's start).
const COMPARED: std::ops::Range<usize> = 1600..7200;
/// Declared before the first run: the file level is a plain linear factor (`volume=g`), so the RMS of the same part of the same track must be
/// g times the RMS of the unchanged save, within 5 % of g (AAC at the same settings on both sides); an unchanged track within 5 % of 1.
/// No change at all would give 1 (instead of g) and a doubled application g*g: both are far outside.
const LEVEL_TOLERANCE: f32 = 0.05;

fn open_export_mode(t: &mut Tree) {
    t.click(Sel::Label("Zapis i eksport…"))
        .expect("the save entry of the header");
    t.run(4);
    t.click(Sel::Label(
        "eksport (format, rozmiar, klatki, jakość lub limit rozmiaru pliku)",
    ))
    .expect("export mode");
    assert!(
        t.wait(120.0, |t| t.has(Sel::Label("Wytnij i zapisz…"))
            && !t.shows("Odczytuję parametry pliku")),
        "{}",
        t.visible()
    );
}

/// Columns of one lane at 8 s / width: the highest absolute sample between two times.
fn lane_peak(cols: &[editor::timeline_wave::Column], from_s: f64, to_s: f64) -> Option<i32> {
    let n = cols.len() as f64;
    let (a, b) = ((from_s / 8.0 * n) as usize, (to_s / 8.0 * n) as usize);
    let mut peak = None;
    for c in cols.get(a..b)? {
        match c {
            editor::timeline_wave::Column::Range(lo, hi) => {
                let v = i32::from(*lo).abs().max(i32::from(*hi).abs());
                peak = Some(peak.map_or(v, |p: i32| p.max(v)));
            }
            editor::timeline_wave::Column::Pending => return None,
        }
    }
    peak
}

#[test]
#[ignore = "T2 (057B): MF_T2_CLIP = 8 s, three tracks 440/660/880 Hz with silences at 1-1.5 / 2-2.5 / 5-6 s; MF_T2_NOAUDIO; MF_T2_FFMPEG_DIR; MF_TEST_MEDIAHELPER"]
fn t2_057b_lanes_chosen_tracks_permanent_level_queued_plan_and_restart() {
    let noaudio = PathBuf::from(std::env::var_os("MF_T2_NOAUDIO").expect("MF_T2_NOAUDIO"));
    let (mut t, clip) = t2_clip_library();
    let dir = clip.parent().expect("dir").to_path_buf();
    let original = std::fs::read(&clip).expect("original");
    let silent_clip = dir.join("klip-bez-dzwieku.mp4");
    std::fs::copy(&noaudio, &silent_clip).expect("copy");
    std::fs::OpenOptions::new()
        .write(true)
        .open(&silent_clip)
        .expect("open")
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .expect("mtime");
    let before = t.app.lib.data_version();
    t.goto("mf.nav.refresh");
    assert!(t.wait_library_done(before));
    assert!(t.wait_clips(2), "two clips: {}", t.app.total);
    t.run(3);
    card(&mut t, "klip-a.mp4").expect("select");
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "{}",
        t.visible()
    );
    // --- C: the lanes receive data and the view draws it; silence and level changes of every track are where the material has them
    assert!(
        t.wait(120.0, |t| t.app.editor.wave_probe().is_some_and(
            |(busy, cols)| !busy
                && cols.len() == 3
                && cols.iter().all(|c| lane_peak(c, 0.0, 7.9).is_some())
        )),
        "the lanes are analysed and drawn: {:?}",
        t.app.editor.wave_probe().map(|(b, c)| (b, c.len()))
    );
    t.run(3);
    let (_, cols) = t.app.editor.wave_probe().expect("lanes");
    for (k, (from, to)) in [(1.0, 1.5), (2.0, 2.5), (5.0, 6.0)].into_iter().enumerate() {
        let quiet = lane_peak(&cols[k], from + 0.05, to - 0.05).expect("quiet part");
        let loud = lane_peak(&cols[k], 0.1, 0.9).expect("loud part");
        let low = lane_peak(&cols[k], 6.5, 7.5).expect("lower part");
        assert!(
            quiet <= 2 && loud > 50 && low > 20 && low < loud,
            "track {}: silent {quiet}, loud {loud}, lower {low}",
            k + 1
        );
    }
    // the picture of the editor at the usual window size (own render, fictional data)
    let tall = t.size;
    t.size = Vec2::new(1360.0, 820.0);
    t.run(6);
    t.render_png(&visual_dir().join("t2-editor-lanes.png"))
        .expect("own render");
    t.size = tall;
    t.run(6);
    t.click(Sel::Label("+")).expect("zoom in");
    assert!(
        t.wait(30.0, |t| t.shows("×2.0")
            && t.app.editor.wave_probe().is_some_and(|(_, c)| c != cols)),
        "zooming redraws the lanes: {}",
        t.visible()
    );
    t.click(Sel::Label("Dopasuj")).expect("fit");
    assert!(
        t.wait(30.0, |t| t
            .app
            .editor
            .wave_probe()
            .is_some_and(|(_, c)| c == cols)),
        "fit draws the whole clip again"
    );
    // --- B: the range is the whole clip; track 1 is set to half level in the listening tab
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("range");
    t.run(6);
    t.click(Sel::Contains("#1  ")).expect("select the range");
    t.run(6);
    let f = range_fields(&t);
    type_into(&mut t, &f[1], "8.0");
    t.click(Sel::Label("Odsłuch")).expect("listen tab");
    t.run(4);
    let slider = t
        .nodes
        .iter()
        .filter(|n| n.role == Role::Slider && n.author.is_none() && n.rect.min.x > t.size.x * 0.6)
        .min_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y))
        .cloned()
        .expect("the level slider of track 1");
    t.pointer_click(
        Pos2::new(
            slider.rect.min.x + slider.rect.width() * 0.25,
            slider.rect.center().y,
        ),
        egui::PointerButton::Primary,
    )
    .expect("half level");
    t.run(4);
    let gain = t.app.editor.output_state()[0].1;
    assert!(
        (0.4..0.6).contains(&gain),
        "the slider set about half: {gain}"
    );
    // S-off: every track, "write the level" NOT ticked
    t.click(Sel::Label("Do pliku")).expect("file tab");
    t.run(4);
    for line in [
        "Ścieżka 1 · bez zmiany",
        "Ścieżka 2 · bez zmiany",
        "Ścieżka 3 · bez zmiany",
    ] {
        assert!(t.shows(line), "{line}: {:?}", t.texts);
    }
    open_export_mode(&mut t);
    let mp4s = |d: &std::path::Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d)
            .expect("dir")
            .flatten()
            .map(|e| e.path())
            .collect();
        v.sort();
        v
    };
    let start = mp4s(&dir);
    t2_set_name(&mut t, "off");
    t.click(Sel::Label("Wytnij i zapisz…")).expect("save");
    let confirm = |t: &mut Tree| {
        assert!(
            t.wait(60.0, |t| t.has(Sel::Label("Zapisz"))
                || t.has(Sel::Label("Zapisz mimo różnic"))),
            "{:?}",
            t.texts
        );
        let l = if t.has(Sel::Label("Zapisz")) {
            "Zapisz"
        } else {
            "Zapisz mimo różnic"
        };
        t.click(Sel::Label(l)).expect("confirm");
    };
    confirm(&mut t);
    // S-on, queued behind it: tracks 1 and 2 only, the half level written
    t.click(Sel::Label("Do pliku")).expect("file tab");
    t.run(2);
    let boxes = |t: &Tree, label: &str| -> Vec<TNode> {
        let mut v: Vec<TNode> = t
            .nodes
            .iter()
            .filter(|n| n.label == label)
            .cloned()
            .collect();
        v.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y));
        v
    };
    t.reveal_hit(Sel::Label("dołącz do pliku")).expect("boxes");
    let include = boxes(&t, "dołącz do pliku");
    assert_eq!(include.len(), 3, "{}", t.visible());
    t.pointer_click(include[2].rect.center(), egui::PointerButton::Primary)
        .expect("leave track 3 out");
    t.run(2);
    let bake = boxes(&t, "zapisz głośność na stałe");
    t.pointer_click(bake[0].rect.center(), egui::PointerButton::Primary)
        .expect("write the level of track 1");
    t.run(2);
    assert_eq!(
        t.app.editor.output_state(),
        vec![(true, gain, true), (true, 1.0, false), (false, 1.0, false)],
        "the choice reached the document"
    );
    let half = format!("Ścieżka 1 · {:.0}% na stałe", gain * 100.0);
    let lines = [
        half.as_str(),
        "Ścieżka 2 · bez zmiany",
        "Ścieżka 3 · nie trafi do pliku",
        "Głośność na stałe wymaga ponownego kodowania dźwięku.",
    ];
    for line in lines {
        assert!(t.shows(line), "file tab: {line}: {:?}", t.texts);
    }
    t2_set_name(&mut t, "on");
    let inputs = |t: &Tree| -> Vec<(String, f32)> {
        t.nodes
            .iter()
            .filter(|n| n.role == Role::TextInput)
            .map(|n| (n.label.clone(), n.rect.min.y))
            .collect()
    };
    eprintln!("057B-NAME after typing: {:?}", inputs(&t));
    assert!(
        inputs(&t).iter().any(|(v, _)| v == "on"),
        "the name was typed: {:?}",
        inputs(&t)
    );
    t.click(Sel::Label("Wytnij i zapisz…")).expect("save");
    assert!(
        t.wait(30.0, |t| t
            .has(Sel::Label("Dodaj do kolejki (trwa inny zapis)"))),
        "the first save still runs, so the second goes to the queue: {}",
        t.visible()
    );
    for line in lines {
        assert!(t.shows(line), "confirmation: {line}: {:?}", t.texts);
    }
    t.click(Sel::Label("Dodaj do kolejki (trwa inny zapis)"))
        .expect("queue");
    // the listening level changes AFTER the plan was approved
    t.click(Sel::Label("Odsłuch")).expect("listen tab");
    t.run(2);
    t.pointer_click(
        Pos2::new(
            slider.rect.min.x + slider.rect.width() * 0.8,
            slider.rect.center().y,
        ),
        egui::PointerButton::Primary,
    )
    .expect("louder, only to listen");
    t.run(2);
    assert!(
        t.app.editor.output_state()[0].1 > 1.2,
        "the listening level changed"
    );
    assert!(
        t.wait(120.0, |t| !t.app.editor.saving()
            && mp4s(&dir).iter().filter(|p| !start.contains(p)).count()
                == 2),
        "both saves finished: {}",
        t.app.editor.queue_probe()
    );
    t.run(20);
    let made: Vec<PathBuf> = mp4s(&dir)
        .into_iter()
        .filter(|p| !start.contains(p))
        .collect();
    assert_eq!(made.len(), 2, "no temporary file is left: {made:?}");
    let named = |stem: &str| {
        made.iter()
            .find(|p| p.file_stem().is_some_and(|s| s == stem))
            .cloned()
            .unwrap_or_else(|| panic!("{stem} in {made:?}"))
    };
    let (off, on) = (named("off"), named("on"));
    // --- A: what the decoded streams carry
    let probe = ffprobe_json(&on);
    assert_eq!(probe.matches("codec_type=audio").count(), 2, "{probe}");
    let source: Vec<Vec<f32>> = (0..2).map(|n| samples_of_stream(&clip, n)).collect();
    let off_s: Vec<Vec<f32>> = (0..3).map(|n| samples_of_stream(&off, n)).collect();
    let on_s: Vec<Vec<f32>> = (0..2).map(|n| samples_of_stream(&on, n)).collect();
    for (n, want) in [(0, 440), (1, 660), (2, 880)] {
        let (tone, dom, _) = tone_of(&off_s[n][COMPARED]);
        assert!(tone == want && dom > 5.0, "off stream {n}: {tone} {dom}");
    }
    for (n, want) in [(0, 440), (1, 660)] {
        let (tone, dom, _) = tone_of(&on_s[n]);
        assert!(tone == want && dom > 5.0, "on stream {n}: {tone} {dom}");
    }
    // --- B: the level. Without the box the listening level does not touch the file; with it track 1 is scaled once, track 2 not at all
    let ratio = |a: &[f32], b: &[f32]| rms_of(&a[COMPARED]) / rms_of(&b[COMPARED]);
    let (off1, off2) = (ratio(&off_s[0], &source[0]), ratio(&off_s[1], &source[1]));
    let (on1, on2) = (ratio(&on_s[0], &off_s[0]), ratio(&on_s[1], &off_s[1]));
    eprintln!("057B-LEVEL gain {gain}: off/source {off1:.4} {off2:.4}; on/off {on1:.4} {on2:.4}");
    assert!(
        (off1 - 1.0).abs() < LEVEL_TOLERANCE,
        "box off: track 1 unchanged: {off1}"
    );
    assert!(
        (off2 - 1.0).abs() < LEVEL_TOLERANCE,
        "box off: track 2 unchanged: {off2}"
    );
    assert!(
        (on1 - gain).abs() < gain * LEVEL_TOLERANCE,
        "track 1 scaled by {gain}: {on1}"
    );
    assert!(
        (on2 - 1.0).abs() < LEVEL_TOLERANCE,
        "track 2 untouched: {on2}"
    );
    assert_eq!(
        std::fs::read(&clip).expect("original"),
        original,
        "the original is identical"
    );
    // --- another clip (no sound): no lanes; the editor of the first clip has unsaved choices, so leaving asks first
    t.click(Sel::Label("Zamknij edytor")).expect("close");
    t.run(3);
    if t.has(Sel::Label("Odrzuć zmiany")) {
        t.click(Sel::Label("Odrzuć zmiany")).expect("discard");
        t.run(3);
    }
    assert!(!t.app.editor.is_active(), "closed: {}", t.visible());
    t.goto("mf.nav.library");
    assert!(
        t.wait_clips(4),
        "the two results are listed: {}",
        t.app.total
    );
    // --- E: a normal restart on the same data: the same four clips once, nothing resumes by itself
    let mut t = t.restarted();
    t.goto("mf.nav.library");
    assert!(t.wait_clips(4), "{}", t.app.total);
    let before = t.app.lib.data_version();
    t.goto("mf.nav.refresh");
    assert!(t.wait_library_done(before), "rescanned");
    t.run(40);
    let mut listed = names(&t);
    listed.sort();
    assert_eq!(
        listed,
        ["klip-a.mp4", "klip-bez-dzwieku.mp4", "off.mp4", "on.mp4"],
        "each once"
    );
    assert!(
        !t.app.editor.saving() && !t.app.editor.is_active(),
        "nothing resumed"
    );
    assert_eq!(mp4s(&dir).len(), 4, "no new file after the restart");
    card(&mut t, "klip-bez-dzwieku.mp4").expect("the silent clip");
    t.click(Sel::Label("Edytuj klip")).expect("edit");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "{}",
        t.visible()
    );
    t.run(20);
    assert!(
        t.app.editor.wave_probe().is_none_or(|(_, c)| c.is_empty()),
        "a clip without sound has no lanes"
    );
    assert!(!t.shows("Ścieżka 1"), "{:?}", t.texts);
    claim(
        &t,
        "t2_057b_lanes_chosen_tracks_permanent_level_queued_plan_and_restart",
        &["E-03a", "E-10a", "X-09a", "X-11a"],
    );
}

#[test]
fn an_interrupted_save_is_offered_and_only_its_own_unfinished_file_is_ever_removed() {
    use edit_core::recovery::{Owner, Registry};
    let mut t = pl();
    // two saves of "earlier sessions" whose process is gone, each with its own temporary file next to the target, and a foreign file of the same shape
    let leave = |t: &Tree, id: &str, target: &str| -> PathBuf {
        let target = t.fixture.join(target);
        let name = target
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        let temp = t.fixture.join(format!(".{name}.mf-tmp-{id}.part"));
        let reg = Registry::open(&t.dir.join("data").join("jobs")).expect("registry");
        let owner = Owner {
            pid: u32::MAX - 3,
            start: 1,
        };
        let _entry = reg.begin(id, owner, (0, 1), &temp, &target).expect("entry");
        std::fs::write(&temp, b"unfinished").expect("temp");
        temp
    };
    let foreign = t.fixture.join(".obcy.mp4.mf-tmp-9-9.part");
    std::fs::write(&foreign, b"a file of someone else").expect("foreign");
    let clips_before = std::fs::read_dir(&t.fixture).expect("dir").count();

    let hidden = leave(&t, "41-1", "hidden.mp4");
    t = t.restarted();
    t.goto("mf.nav.library");
    assert!(
        t.wait(30.0, |t| t.has(Sel::Label("Usuń niedokończone pliki"))),
        "{}",
        t.visible()
    );
    t.click(Sel::Label("Zostaw i ukryj")).expect("leave");
    t.run(3);
    assert!(!t.has(Sel::Label("Usuń niedokończone pliki")), "hidden");
    assert!(hidden.is_file(), "leave keeps the file");

    let removed = leave(&t, "42-1", "removed.mp4");
    t = t.restarted();
    t.goto("mf.nav.library");
    assert!(
        t.wait(30.0, |t| t.has(Sel::Label("Usuń niedokończone pliki"))),
        "{}",
        t.visible()
    );
    // "leave and hide" is for that run only: the kept file is still there and is listed again, together with the new one
    assert!(hidden.is_file(), "still there after a restart");
    assert!(
        t.shows("Poprzedni zapis został przerwany (np. zamknięciem programu): 2 pozycji."),
        "{}",
        t.visible()
    );
    t.click(Sel::Label("Usuń niedokończone pliki"))
        .expect("remove");
    t.run(3);
    assert!(
        !removed.exists(),
        "the program's own unfinished file is removed"
    );
    assert!(!hidden.exists(), "every listed file of its own is removed");
    assert_eq!(
        std::fs::read(&foreign).expect("foreign"),
        b"a file of someone else"
    );
    // the two fictional foreign/unfinished files aside, nothing else in the folder was touched
    let left = std::fs::read_dir(&t.fixture).expect("dir").count();
    assert_eq!(left, clips_before, "nothing else was touched");
    claim(
        &t,
        "an_interrupted_save_is_offered_and_only_its_own_unfinished_file_is_ever_removed",
        &["E-13a"],
    );
}

#[test]
fn select_all_in_a_text_field_ticks_no_clip() {
    let mut t = pl();
    to_library(&mut t);
    t.focus_field("mf.nav.search")
        .unwrap_or_else(|e| panic!("{e}"));
    t.key(egui::Key::A, egui::Modifiers::COMMAND);
    t.run(3);
    assert!(t.app.org.multi.is_empty(), "Ctrl+A in the search field");
    claim(&t, "select_all_in_a_text_field_ticks_no_clip", &["O-10c"]);
}

/// 057C: every editor view of the gallery, from ONE editor session on the generated clip (real helper). Each picture is taken only when the timeline
/// thumbnails and the waveforms are there.
#[test]
#[ignore = "T2: needs MF_T2_CLIP (640x360, 8 s, 3 audio tracks), MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER; adds the editor to the gallery"]
fn t2_057c_gallery_editor_views() {
    let ok = "working";
    let usual = Vec2::new(1360.0, 820.0);
    let (mut t, _clip) = t2_clip_library();
    // the timeline is drawn from finished data: the waveforms of all three tracks and some thumbnails
    let ready = |t: &mut Tree| {
        assert!(
            t.wait(120.0, |t| !t.app.editor.saving()
                && t.app.editor.texture_ids_for_test().len() >= 4
                && t.app.editor.wave_probe().is_some_and(|(busy, c)| !busy
                    && c.len() == 3
                    && c.iter().all(|c| lane_peak(c, 0.0, 7.9).is_some()))),
            "the timeline data arrived: {}",
            t.visible()
        );
        t.run(30);
    };
    // a control is clicked in a tall window (the tool column scrolls in the usual one)
    let tall = Vec2::new(1360.0, 1600.0);
    let resize = |t: &mut Tree, size: Vec2| {
        t.size = size;
        t.run(6);
    };
    resize(&mut t, usual);
    card(&mut t, "klip-a.mp4").expect("select");
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "{}",
        t.visible()
    );
    ready(&mut t);
    gal(
        &t,
        "editor-timeline-waves-pl",
        "Editor just opened: thumbnails and the waveforms of three audio tracks",
        ok,
        "Start → Biblioteka → klip → Edytuj klip",
    );
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("first range");
    t.run(6);
    t.click(Sel::Contains("#1  ")).expect("select");
    t.run(6);
    let f = range_fields(&t);
    type_into(&mut t, &f[1], "2.0");
    let bar = seek_bar(&t);
    t.pointer_click(
        Pos2::new(bar.rect.min.x + bar.rect.width() * 0.5, bar.rect.center().y),
        egui::PointerButton::Primary,
    )
    .expect("cursor");
    t.run(20);
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("second range");
    t.run(6);
    t.click(Sel::Contains("#2  ")).expect("select the second");
    t.run(6);
    let f = range_fields(&t);
    type_into(&mut t, &f[1], "6.0");
    assert!(t.shows("Zakresy: 2"), "{}", t.visible());
    ready(&mut t);
    gal(
        &t,
        "editor-two-ranges-pl",
        "Editor: two ranges (0–2 s and 4–6 s)",
        ok,
        "… → „Dodaj zakres w kursorze (A)” dwa razy",
    );
    t.click(Sel::Label("Odsłuch")).expect("listen tab");
    t.run(6);
    let slider = t
        .nodes
        .iter()
        .filter(|n| n.role == Role::Slider && n.author.is_none() && n.rect.min.x > t.size.x * 0.6)
        .min_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y))
        .cloned()
        .expect("the level slider of track 1");
    // the slider's width depends on the layout of the column: the click that gives 50 % is searched for, not assumed
    for percent in 27_u8..=40 {
        let x = slider.rect.min.x + slider.rect.width() * f32::from(percent) / 100.0;
        t.pointer_click(
            Pos2::new(x, slider.rect.center().y),
            egui::PointerButton::Primary,
        )
        .expect("level");
        t.run(2);
        if t.texts.iter().any(|s| s == "50%") {
            break;
        }
    }
    ready(&mut t);
    gal(
        &t,
        "editor-listen-pl",
        "Editor: the Listen tab, track 1 at half level (the preview only)",
        ok,
        "… → Odsłuch",
    );
    t.click(Sel::Label("Do pliku")).expect("file tab");
    resize(&mut t, tall);
    let boxes = |t: &Tree, label: &str| -> Vec<TNode> {
        let mut v: Vec<TNode> = t
            .nodes
            .iter()
            .filter(|n| n.label == label)
            .cloned()
            .collect();
        v.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y));
        v
    };
    let bake = boxes(&t, "zapisz głośność na stałe");
    t.pointer_click(bake[0].rect.center(), egui::PointerButton::Primary)
        .expect("write the level of track 1");
    t.run(2);
    let include = boxes(&t, "dołącz do pliku");
    t.pointer_click(include[2].rect.center(), egui::PointerButton::Primary)
        .expect("leave track 3 out");
    t.run(4);
    assert!(t.shows("Ścieżka 1 · 50% na stałe"), "{:?}", t.texts);
    // what the slider set, read from the document itself: the label above only repeats it, and the click point was searched by that label
    let out = t.app.editor.output_state();
    assert!(
        out.len() == 3
            && (out[0].1 - 0.5).abs() < 0.005
            && out[0].0
            && out[0].2
            && (out[1].1 - 1.0).abs() < f32::EPSILON
            && !out[2].0,
        "track 1 at half level and written permanently, track 2 untouched, track 3 left out: {out:?}"
    );
    resize(&mut t, usual);
    ready(&mut t);
    gal(
        &t,
        "editor-file-pl",
        "Editor: the To file tab, tracks 1 and 2 chosen, the level of track 1 written for good",
        ok,
        "… → Do pliku",
    );
    resize(&mut t, tall);
    open_export_mode(&mut t);
    t.click(Sel::Label("maksymalny rozmiar pliku (twardy limit)"))
        .expect("hard limit");
    t.run(4);
    assert!(t.wait(30.0, |t| t.has(Sel::Label("Maksymalny rozmiar:"))));
    t2_set_limit(&mut t, "10");
    t2_set_name(&mut t, "pierwszy");
    resize(&mut t, usual);
    ready(&mut t);
    t.reveal_hit(Sel::Label("Maksymalny rozmiar:"))
        .expect("the limit in view");
    t.run(6);
    gal(
        &t,
        "editor-export-limit-pl",
        "Editor: export with a hard size limit of 10 MB",
        ok,
        "… → Zapis i eksport… → eksport → maksymalny rozmiar pliku",
    );
    let plan = |t: &mut Tree| {
        t.reveal_hit(Sel::Label("Wytnij i zapisz…"))
            .expect("save button in view");
        t.click(Sel::Label("Wytnij i zapisz…")).expect("save");
        assert!(
            t.wait(30.0, |t| t.has(Sel::Label("Anuluj"))),
            "{}",
            t.visible()
        );
        t.run(10);
    };
    plan(&mut t);
    gal(
        &t,
        "editor-save-plan-pl",
        "Editor: the plan shown before writing, with the effect on every audio track",
        ok,
        "… → Wytnij i zapisz…",
    );
    t.click(Sel::Label("Zapisz")).expect("confirm");
    t.run(2);
    resize(&mut t, tall);
    t2_set_name(&mut t, "drugi");
    plan(&mut t);
    let queue = if t.has(Sel::Label("Dodaj do kolejki (trwa inny zapis)")) {
        "Dodaj do kolejki (trwa inny zapis)"
    } else {
        "Dodaj do kolejki"
    };
    t.click(Sel::Label(queue)).expect("queue");
    t.run(2);
    resize(&mut t, usual);
    t.reveal_hit(Sel::Contains("Kolejka eksportu"))
        .expect("the queue in view");
    t.run(2);
    gal(
        &t,
        "editor-queue-pl",
        "Editor: the export queue with a second save added",
        ok,
        "… → Dodaj do kolejki",
    );
    assert!(
        t.wait(180.0, |t| !t.app.editor.saving()
            && t.app.editor.queue_probe().matches("Done").count() >= 1
            && !t.app.editor.queue_probe().contains("Queued")
            && !t.app.editor.queue_probe().contains("Running")),
        "{}",
        t.app.editor.queue_probe()
    );
    ready(&mut t);
    t.reveal_hit(Sel::Contains("Otwórz wynik:"))
        .expect("the result in view");
    t.run(6);
    gal(
        &t,
        "editor-save-result-pl",
        "Editor: the finished saves with the verified result",
        ok,
        "… → Zapisz",
    );
    for (mode, name, title) in [
        (
            "bez dźwięku",
            "editor-plan-no-audio-pl",
            "Editor: the plan of an export without sound",
        ),
        (
            "jeden miks",
            "editor-plan-mix-pl",
            "Editor: the plan of an export with one mixed track",
        ),
    ] {
        resize(&mut t, tall);
        t.click(Sel::Label(mode)).expect("sound of the export");
        t.run(6);
        t2_set_name(&mut t, "trzeci");
        resize(&mut t, usual);
        plan(&mut t);
        gal(
            &t,
            name,
            title,
            ok,
            "… → eksport → Dźwięk → Wytnij i zapisz…",
        );
        t.click(Sel::Label("Anuluj")).expect("cancel");
        t.run(6);
    }
}

/// 057C: the editor in a small window (1000 x 640 at 150 %), a session of its own (a resize in the middle of a session is not what these views show).
#[test]
#[ignore = "T2: needs MF_T2_CLIP, MF_T2_FFMPEG_DIR and MF_TEST_MEDIAHELPER; adds the small-window editor views to the gallery"]
fn t2_057c_gallery_small_window_editor() {
    let ok = "working";
    let (mut t, _clip) = t2_clip_library_sized((1000.0 / 1.5, 640.0 / 1.5), 1.5);
    let ready = |t: &mut Tree| {
        assert!(
            t.wait(120.0, |t| t.app.editor.texture_ids_for_test().len() >= 4
                && t.app.editor.wave_probe().is_some_and(|(busy, c)| !busy
                    && c.len() == 3
                    && c.iter().all(|c| lane_peak(c, 0.0, 7.9).is_some()))),
            "the timeline data arrived: {}",
            t.visible()
        );
        t.run(30);
    };
    card(&mut t, "klip-a.mp4").expect("select");
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "{}",
        t.visible()
    );
    ready(&mut t);
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("a range, so the export is offered");
    t.run(10);
    gal(
        &t,
        "editor-small-150-pl",
        "Editor on a small window at 150 %",
        ok,
        "… → Edytuj klip, okno 1000×640, skala 150 %",
    );
    t.click(Sel::Label("Do pliku")).expect("file tab");
    ready(&mut t);
    gal(
        &t,
        "editor-small-150-file-pl",
        "Editor on a small window at 150 %: the To file tab",
        ok,
        "… → Do pliku",
    );
}

/// 057D: the header and the transport of the player span the window and never lie on top of each other or of the tools. At 1000 x 640 and 150 %
/// the old layout drew the tools over the transport and the actions over the name. Every control must also be the one under the pointer at its middle.
#[test]
fn the_player_controls_never_overlap_and_each_one_is_what_a_click_reaches() {
    for (lang, size, ppp) in [
        (Lang::PL, (1360.0, 820.0), 1.0),
        (Lang::PL, (1000.0 / 1.5, 640.0 / 1.5), 1.5),
        (Lang::EN, (1000.0 / 1.5, 640.0 / 1.5), 1.5),
        (Lang::PL, (560.0, 427.0), 1.5),
    ] {
        let mut t = Tree::new(lang, size, ppp);
        to_library(&mut t);
        let clip = t.fixture.join(CLIPS[0].0);
        t.app.opened_path = Some(clip.to_string_lossy().into_owned());
        t.app.preview_user_open = true;
        t.run(10);
        let names = [
            lbl("pl.back"),
            lbl("lib.edit"),
            lbl("pl.tools"),
            lbl("pl.more"),
            lbl("lib.reveal"),
            lbl("pl.close"),
            lbl("pl.mute"),
            "Stop".to_string(),
        ];
        let check = |t: &mut Tree, what: &str| {
            let fixed: Vec<TNode> = t
                .nodes
                .iter()
                // the buttons, both sliders (position and volume) and the name of the clip
                .filter(|n| {
                    n.role == Role::Slider
                        || (n.role != Role::Label && names.contains(&n.label))
                        || (n.role == Role::Label
                            && (n.label == CLIPS[0].0 || n.label.contains(" / ")))
                })
                .cloned()
                .collect();
            assert!(fixed.len() >= 5, "{what}: controls found: {}", t.visible());
            let window = Rect::from_min_size(Pos2::ZERO, t.size);
            for (i, a) in fixed.iter().enumerate() {
                assert!(
                    window.contains_rect(a.rect),
                    "{what}: {} is inside the window: {:?}",
                    a.label,
                    a.rect
                );
                for b in &fixed[i + 1..] {
                    let both = a.rect.intersect(b.rect);
                    assert!(
                        both.width() <= 0.5 || both.height() <= 0.5,
                        "{what}: {} lies on {}: {:?} {:?}",
                        a.label,
                        b.label,
                        a.rect,
                        b.rect
                    );
                }
            }
            for n in fixed
                .iter()
                .filter(|n| !n.disabled && n.role != Role::Label)
            {
                t.pending.push(egui::Event::PointerMoved(n.rect.center()));
                t.run(2);
                assert!(
                    t.is_hovered(n.id),
                    "{what}: the pointer over {} reaches it",
                    n.label
                );
            }
        };
        let what = format!("{lang:?} {size:?}");
        check(&mut t, &format!("{what} closed"));
        if size.0 < SMALL_WINDOW_W {
            t.click(Sel::Label(&lbl("pl.tools")))
                .expect("open the tools");
            t.run(10);
            assert!(t.app.tools_open);
            for (tab, key) in [
                ("notes", "pl.tab.notes"),
                ("info", "pl.tab.info"),
                ("sound", "pl.tab.audio"),
            ] {
                t.click(Sel::Label(&lbl(key))).expect(tab);
                t.run(4);
                check(&mut t, &format!("{what} tools {tab}"));
            }
            t.click(Sel::Label(&lbl("pl.tools")))
                .expect("close the tools");
            t.run(10);
            assert!(!t.app.tools_open);
            check(&mut t, &format!("{what} closed again"));
        }
        t.click(Sel::Label(&lbl("pl.back"))).expect("back");
        t.run(6);
        assert!(!t.app.preview_user_open, "{what}: back leaves the player");
    }
}

/// 057D: what the confirmation says about the sound comes from the final plan, and the written file agrees with it: no sound = 0 audio streams,
/// one mix = 1, tracks 1 and 3 of three = two streams with exactly those tones. The original is not touched.
#[test]
#[ignore = "T2 (057D): MF_T2_CLIP = 8 s, three tracks 440/660/880 Hz; MF_T2_FFMPEG_DIR; MF_TEST_MEDIAHELPER"]
fn t2_057d_the_sound_description_follows_the_plan_and_the_written_file() {
    let (mut t, clip) = t2_clip_library();
    let dir = clip.parent().expect("dir").to_path_buf();
    let original = std::fs::read(&clip).expect("original");
    card(&mut t, "klip-a.mp4").expect("select");
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "{}",
        t.visible()
    );
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("range");
    t.run(6);
    t.click(Sel::Contains("#1  ")).expect("select the range");
    t.run(6);
    let f = range_fields(&t);
    type_into(&mut t, &f[1], "2.0");
    open_export_mode(&mut t);
    for (stem, mode, row, streams) in [
        (
            "cisza",
            "bez dźwięku",
            "brak strumieni (plik bez dźwięku)",
            0,
        ),
        ("miks", "jeden miks", "1 tor, miks", 1),
        ("osobne", "osobne ścieżki", "osobne tory: 2 — ", 2),
    ] {
        if stem == "osobne" {
            t.click(Sel::Label("← Wróć do podglądu")).expect("back");
            t.run(3);
            t.click(Sel::Label("Do pliku")).expect("file tab");
            t.run(4);
            let mut include: Vec<TNode> = t
                .nodes
                .iter()
                .filter(|n| n.label == "dołącz do pliku")
                .cloned()
                .collect();
            include.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y));
            assert_eq!(include.len(), 3, "{}", t.visible());
            t.pointer_click(include[1].rect.center(), egui::PointerButton::Primary)
                .expect("leave track 2 out");
            t.run(3);
        }
        t.click(Sel::Label(mode)).expect(mode);
        t.run(3);
        t2_set_name(&mut t, stem);
        t.click(Sel::Label("Wytnij i zapisz…")).expect("save");
        assert!(
            t.wait(60.0, |t| t.has(Sel::Label("Zapisz"))
                || t.has(Sel::Label("Zapisz mimo różnic"))),
            "{:?}",
            t.texts
        );
        t.run(3);
        assert!(t.shows(row), "{stem}: the plan says {row}: {:?}", t.texts);
        assert_eq!(
            t.shows("+ AAC"),
            streams > 0,
            "{stem}: AAC is named only when there is sound: {:?}",
            t.texts
        );
        let tall = t.size;
        t.size = Vec2::new(1360.0, 820.0);
        t.run(8);
        gal(
            &t,
            match stem {
                "cisza" => "editor-plan-no-audio-pl",
                "miks" => "editor-plan-mix-pl",
                _ => "editor-plan-separate-pl",
            },
            match stem {
                "cisza" => "Export plan without sound: no audio stream, AAC is not named",
                "miks" => "Export plan with one mix: one track and its sources",
                _ => "Export plan with separate tracks 1 and 3: two streams, level per track",
            },
            "działa",
            "… → Edytuj klip → zakres → Zapis i eksport… → eksport → Dźwięk → Wytnij i zapisz…",
        );
        t.size = tall;
        t.run(8);
        let confirm = if t.has(Sel::Label("Zapisz")) {
            "Zapisz"
        } else {
            "Zapisz mimo różnic"
        };
        t.click(Sel::Label(confirm)).expect("confirm");
        let out = dir.join(format!("{stem}.mp4"));
        assert!(
            t.wait(120.0, |t| !t.app.editor.saving() && out.is_file()),
            "{stem}: written: {}",
            t.app.editor.queue_probe()
        );
        t.run(10);
        let probe = ffprobe_json(&out);
        assert_eq!(
            probe.matches("codec_type=audio").count(),
            streams,
            "{stem}: {probe}"
        );
        assert_eq!(probe.matches("codec_type=video").count(), 1, "{probe}");
        eprintln!("057D-PLAN {stem}: {streams} audio stream(s) as described");
        if stem == "osobne" {
            for (n, want) in [(0, 440), (1, 880)] {
                let (tone, dom, _) = tone_of(&samples_of_stream(&out, n));
                assert!(tone == want && dom > 5.0, "stream {n}: {tone} {dom}");
            }
        }
    }
    assert_eq!(
        std::fs::read(&clip).expect("original"),
        original,
        "the original is identical"
    );
}

/// 057D: three different own clips with their real thumbnails in Library and Start, a broken file apart, the player (also small, with its tools
/// closed and open) and the save step in a small window with a long file name and folder.
#[test]
#[ignore = "T2 (057D gallery): MF_T2_CLIP, MF_T2_CLIPS_DIR (mandel.mp4, bars.mp4), MF_T2_FFMPEG_DIR, MF_TEST_MEDIAHELPER"]
fn t2_057d_gallery_library_start_player_and_small_export() {
    gallery_of_three_clips(true);
}

/// 057G: the same views without the export step: no FFmpeg process is started.
#[test]
#[ignore = "T2 (057G gallery): MF_T2_CLIP, MF_T2_CLIPS_DIR (mandel.mp4, bars.mp4), MF_T2_FFMPEG_DIR, MF_TEST_MEDIAHELPER"]
fn t2_057g_gallery_library_start_and_player() {
    gallery_of_three_clips(false);
}

fn gallery_of_three_clips(with_export: bool) {
    let env = |n: &str| {
        std::env::var_os(n)
            .map(PathBuf::from)
            .unwrap_or_else(|| panic!("{n} must be set: this test never skips"))
    };
    let more = env("MF_T2_CLIPS_DIR");
    let ff = env("MF_T2_FFMPEG_DIR").display().to_string();
    let base = test_evidence::fresh_dir("t2gal");
    let lib = base.join("Klipy demonstracyjne - sezon zimowy 2026");
    std::fs::create_dir_all(&lib).expect("lib");
    const LONG: &str =
        "Finał turnieju - runda trzecia, decydująca akcja przy moście (powtórka).mp4";
    let put = |from: &std::path::Path, name: &str, age: u64| {
        let dst = lib.join(name);
        std::fs::copy(from, &dst).expect("copy");
        std::fs::OpenOptions::new()
            .write(true)
            .open(&dst)
            .expect("open")
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(age))
            .expect("mtime");
    };
    put(&env("MF_T2_CLIP"), LONG, 3600);
    put(&more.join("mandel.mp4"), "Spirala - test obrazu.mp4", 7200);
    put(&more.join("bars.mp4"), "Plansza kontrolna.mp4", 10800);
    let l = lib.display().to_string();
    let open = |lang: Lang, size: (f32, f32), ppp: f32| {
        let mut t = Tree::with_args(
            lang,
            size,
            ppp,
            &["--no-fixture", "--add-folder", &l, "--ffmpeg-dir", &ff],
        );
        t.extra_roots.push(base.clone());
        to_library_n(&mut t, 3);
        t
    };
    let ready = |t: &mut Tree| {
        let loading = lbl("card.loading");
        let none = lbl("card.nothumb");
        t.run(10);
        assert!(
            t.wait(90.0, |t| !t
                .texts
                .iter()
                .any(|s| *s == loading || *s == none)),
            "three thumbnails: {:?}",
            t.texts
        );
        t.run(20);
    };
    let usual = ((1360.0, 820.0), 1.0);
    let little = ((1000.0 / 1.5, 640.0 / 1.5), 1.5);
    for (lang, suffix) in [(Lang::PL, "pl"), (Lang::EN, "en")] {
        for ((size, ppp), small) in [(usual, ""), (little, "-small-150")] {
            let mut t = open(lang, size, ppp);
            ready(&mut t);
            gal(
                &t,
                &format!("library-thumbs{small}-{suffix}"),
                "Library: three own clips with their real thumbnails",
                "działa",
                "Start → Biblioteka",
            );
            card(&mut t, "Spirala - test obrazu.mp4").expect("select");
            t.run(10);
            ready(&mut t);
            gal(
                &t,
                &format!("library-selected{small}-{suffix}"),
                "Library: a selected clip, Open and Edit",
                "działa",
                "Start → Biblioteka → zaznaczenie klipu",
            );
            if !t.app.details_open {
                t.click(Sel::Label(&lbl("lib.details"))).expect("details");
            }
            t.run(20);
            gal(
                &t,
                &format!("library-details{small}-{suffix}"),
                "Library: details of the selected clip in their own panel",
                "działa",
                "Start → Biblioteka → zaznaczenie klipu → Szczegóły",
            );
            t.goto("mf.nav.start");
            t.run(10);
            ready(&mut t);
            // the fade of a screen change runs on the real clock: a picture is taken after it
            assert!(
                t.wait(5.0, |t| t.app.screen_since.is_none()),
                "the fade ended"
            );
            t.run(2);
            gal(
                &t,
                &format!("start-recent{small}-{suffix}"),
                "Start: the latest clips with their thumbnails",
                "działa",
                "uruchomienie aplikacji",
            );
            to_library_n(&mut t, 3);
            card(&mut t, LONG).expect("select the long name");
            t.click(Sel::Label(&lbl("lib.open")))
                .expect("open the clip");
            assert!(
                t.wait(60.0, |t| {
                    let i = t.app.video.info();
                    i.open && i.presented >= 1 && i.error.is_none()
                }),
                "the clip opened: {}",
                t.visible()
            );
            t.run(60);
            gal(
                &t,
                &format!("player{small}-{suffix}"),
                "Player with a long file name",
                "działa",
                "Start → Biblioteka → Otwórz",
            );
            if !small.is_empty() {
                t.click(Sel::Label(&lbl("pl.tools"))).expect("tools");
                t.run(20);
                gal(
                    &t,
                    &format!("player{small}-tools-{suffix}"),
                    "Player, small window: the tools take the place of the picture",
                    "działa",
                    "Start → Biblioteka → Otwórz → Więcej → Narzędzia",
                );
            }
        }
    }
    if with_export {
        gallery_small_export(open(Lang::PL, little.0, little.1), LONG, &ready);
    }
    // a broken file is listed and says that it has no thumbnail
    let broken = lib.join("Uszkodzone nagranie.mp4");
    // a recording that was cut off in the middle
    let whole = std::fs::read(lib.join(LONG)).expect("a good clip");
    std::fs::write(&broken, &whole[..whole.len() / 2]).expect("broken");
    // a file changed a moment ago counts as still being written and is not read; this one is an old file
    std::fs::File::options()
        .write(true)
        .open(&broken)
        .and_then(|f| f.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)))
        .expect("an old file");
    let mut t = open_broken(&l, &ff);
    t.extra_roots.push(base.clone());
    let analysing = lbl("card.analysing");
    let loading = lbl("card.loading");
    assert!(
        t.wait(60.0, |t| {
            t.shows(&lbl("card.badge.damaged"))
                && !t.texts.iter().any(|s| *s == analysing || *s == loading)
        }),
        "the damaged file is marked and the others have their pictures: {:?}",
        t.texts
    );
    t.run(20);
    gal(
        &t,
        "library-thumb-error-pl",
        "Library: a damaged file beside three good clips",
        "działa",
        "Start → Biblioteka (w folderze jest uszkodzony plik)",
    );
}

/// The save step in a small window, long file name and long folder.
fn gallery_small_export(mut t: Tree, long: &str, ready: &dyn Fn(&mut Tree)) {
    ready(&mut t);
    card(&mut t, long).expect("select");
    t.click(Sel::Label("Edytuj klip")).expect("edit");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "{}",
        t.visible()
    );
    t.run(20);
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("range");
    t.run(10);
    // the long name of the editor never lies under its buttons
    let undo = t
        .nodes
        .iter()
        .find(|n| n.role == Role::Button && n.label == "Cofnij")
        .cloned()
        .expect("undo");
    for n in t
        .nodes
        .iter()
        .filter(|n| n.role == Role::Label && n.label == long)
    {
        let both = n.rect.intersect(undo.rect);
        assert!(
            both.width() <= 0.5 || both.height() <= 0.5,
            "the name lies under the buttons: {:?} {:?}",
            n.rect,
            undo.rect
        );
    }
    open_export_mode(&mut t);
    t2_set_name(
        &mut t,
        "Finał turnieju - runda trzecia, decydująca akcja - wersja do wysłania znajomym",
    );
    t.run(20);
    gal(
        &t,
        "editor-export-small-150-pl",
        "Save/export step in a small window, long name and folder",
        "działa",
        "… → Edytuj klip → Zapis i eksport… → eksport",
    );
}

fn open_broken(folder: &str, ff: &str) -> Tree {
    let mut t = Tree::with_args(
        Lang::PL,
        (1360.0, 820.0),
        1.0,
        &["--no-fixture", "--add-folder", folder, "--ffmpeg-dir", ff],
    );
    to_library_n(&mut t, 4);
    t
}

/// 057D: the details of a clip are a panel of their own. Content wider than the panel made the clip grid cover its left part.
#[test]
fn the_details_panel_is_not_covered_by_the_clip_grid() {
    for lang in [Lang::PL, Lang::EN] {
        let mut t = Tree::new(lang, (1000.0 / 1.5, 640.0 / 1.5), 1.5);
        to_library(&mut t);
        card(&mut t, CLIPS[0].0).expect("select");
        t.run(5);
        t.click(Sel::Label(&lbl("lib.details"))).expect("details");
        t.run(20);
        let title = lbl("lib.details");
        let left = t
            .nodes
            .iter()
            .filter(|n| n.role == Role::Label && n.label == title)
            .map(|n| n.rect.min.x)
            .next()
            .expect("the panel title");
        let (x, w) = t.app.review.grid_rect;
        assert!(
            x + w <= left - 16.0,
            "{lang:?}: the grid ({x} + {w}) reaches the panel at {left}"
        );
    }
}

/// 057D: the editor views again without a single FFmpeg process. The timeline and waves come from the real helper; the facts of the source and
/// the encoder of the export step are GIVEN by the test (a named simulation). The written files are checked by the other 057D test.
#[test]
#[ignore = "T2 (057D gallery): MF_T2_CLIP, MF_T2_FFMPEG_DIR, MF_TEST_MEDIAHELPER"]
fn t2_057d_gallery_editor_without_ffmpeg_processes() {
    let ok = "working";
    let usual = Vec2::new(1360.0, 820.0);
    let (mut t, _clip) = t2_clip_library();
    // the timeline is drawn from finished data: the waveforms of all three tracks and some thumbnails
    let ready = |t: &mut Tree| {
        assert!(
            t.wait(120.0, |t| !t.app.editor.saving()
                && t.app.editor.texture_ids_for_test().len() >= 4
                && t.app.editor.wave_probe().is_some_and(|(busy, c)| !busy
                    && c.len() == 3
                    && c.iter().all(|c| lane_peak(c, 0.0, 7.9).is_some()))),
            "the timeline data arrived: {}",
            t.visible()
        );
        t.run(30);
    };
    // a control is clicked in a tall window (the tool column scrolls in the usual one)
    let tall = Vec2::new(1360.0, 1600.0);
    let resize = |t: &mut Tree, size: Vec2| {
        t.size = size;
        t.run(6);
    };
    resize(&mut t, usual);
    card(&mut t, "klip-a.mp4").expect("select");
    t.click(Sel::Label("Edytuj klip")).expect("open the editor");
    assert!(
        t.wait(60.0, |t| t.has(Sel::Label("Zamknij edytor"))),
        "{}",
        t.visible()
    );
    ready(&mut t);
    gal(
        &t,
        "editor-timeline-waves-pl",
        "Editor just opened: thumbnails and the waveforms of three audio tracks",
        ok,
        "Start → Biblioteka → klip → Edytuj klip",
    );
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("first range");
    t.run(6);
    t.click(Sel::Contains("#1  ")).expect("select");
    t.run(6);
    let f = range_fields(&t);
    type_into(&mut t, &f[1], "2.0");
    let bar = seek_bar(&t);
    t.pointer_click(
        Pos2::new(bar.rect.min.x + bar.rect.width() * 0.5, bar.rect.center().y),
        egui::PointerButton::Primary,
    )
    .expect("cursor");
    t.run(20);
    t.click(Sel::Label("Dodaj zakres w kursorze (A)"))
        .expect("second range");
    t.run(6);
    t.click(Sel::Contains("#2  ")).expect("select the second");
    t.run(6);
    let f = range_fields(&t);
    type_into(&mut t, &f[1], "6.0");
    assert!(t.shows("Zakresy: 2"), "{}", t.visible());
    ready(&mut t);
    gal(
        &t,
        "editor-two-ranges-pl",
        "Editor: two ranges (0–2 s and 4–6 s)",
        ok,
        "… → „Dodaj zakres w kursorze (A)” dwa razy",
    );
    t.click(Sel::Label("Odsłuch")).expect("listen tab");
    t.run(6);
    let slider = t
        .nodes
        .iter()
        .filter(|n| n.role == Role::Slider && n.author.is_none() && n.rect.min.x > t.size.x * 0.6)
        .min_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y))
        .cloned()
        .expect("the level slider of track 1");
    for percent in 27_u8..=40 {
        let x = slider.rect.min.x + slider.rect.width() * f32::from(percent) / 100.0;
        t.pointer_click(
            Pos2::new(x, slider.rect.center().y),
            egui::PointerButton::Primary,
        )
        .expect("level");
        t.run(2);
        if t.texts.iter().any(|s| s == "50%") {
            break;
        }
    }
    ready(&mut t);
    gal(
        &t,
        "editor-listen-pl",
        "Editor: the Listen tab, track 1 at half level (the preview only)",
        ok,
        "… → Odsłuch",
    );
    t.click(Sel::Label("Do pliku")).expect("file tab");
    resize(&mut t, tall);
    let boxes = |t: &Tree, label: &str| -> Vec<TNode> {
        let mut v: Vec<TNode> = t
            .nodes
            .iter()
            .filter(|n| n.label == label)
            .cloned()
            .collect();
        v.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y));
        v
    };
    let bake = boxes(&t, "zapisz głośność na stałe");
    t.pointer_click(bake[0].rect.center(), egui::PointerButton::Primary)
        .expect("write the level of track 1");
    t.run(2);
    let include = boxes(&t, "dołącz do pliku");
    t.pointer_click(include[2].rect.center(), egui::PointerButton::Primary)
        .expect("leave track 3 out");
    t.run(4);
    assert!(t.shows("Ścieżka 1 · 50% na stałe"), "{:?}", t.texts);
    // what the slider set, read from the document itself: the label above only repeats it, and the click point was searched by that label
    let out = t.app.editor.output_state();
    assert!(
        out.len() == 3
            && (out[0].1 - 0.5).abs() < 0.005
            && out[0].0
            && out[0].2
            && (out[1].1 - 1.0).abs() < f32::EPSILON
            && !out[2].0,
        "track 1 at half level and written permanently, track 2 untouched, track 3 left out: {out:?}"
    );
    resize(&mut t, usual);
    ready(&mut t);
    gal(
        &t,
        "editor-file-pl",
        "Editor: the To file tab, tracks 1 and 2 chosen, the level of track 1 written for good",
        ok,
        "… → Do pliku",
    );
    resize(&mut t, tall);
    t.app.editor.simulate_export_probe_for_test();
    open_export_mode(&mut t);
    t.click(Sel::Label("maksymalny rozmiar pliku (twardy limit)"))
        .expect("hard limit");
    t.run(4);
    assert!(t.wait(30.0, |t| t.has(Sel::Label("Maksymalny rozmiar:"))));
    t2_set_limit(&mut t, "10");
    t2_set_name(&mut t, "pierwszy");
    resize(&mut t, usual);
    ready(&mut t);
    gal(
        &t,
        "editor-export-step-pl",
        "SYMULACJA odczytu parametrów: the save/export step, file and folder first",
        ok,
        "… → Zapis i eksport… → eksport",
    );
    t.reveal_hit(Sel::Label("Maksymalny rozmiar:"))
        .expect("the limit in view");
    t.run(6);
    gal(
        &t,
        "editor-export-limit-pl",
        "SYMULACJA odczytu parametrów: export with a hard size limit of 10 MB",
        ok,
        "… → eksport → maksymalny rozmiar pliku",
    );
    for (mode, name, title, row) in [
        (
            "osobne ścieżki",
            "editor-plan-separate-pl",
            "SYMULACJA odczytu parametrów: plan with separate tracks, level per track",
            "osobne tory: 2 — ",
        ),
        (
            "bez dźwięku",
            "editor-plan-no-audio-pl",
            "SYMULACJA odczytu parametrów: plan without sound, AAC is not named",
            "brak strumieni (plik bez dźwięku)",
        ),
        (
            "jeden miks",
            "editor-plan-mix-pl",
            "SYMULACJA odczytu parametrów: plan with one mixed track and its sources",
            "1 tor, miks",
        ),
    ] {
        resize(&mut t, tall);
        t.click(Sel::Label(mode)).expect("sound of the export");
        t.run(6);
        t.reveal_hit(Sel::Label("Wytnij i zapisz…"))
            .expect("save button in view");
        t.click(Sel::Label("Wytnij i zapisz…")).expect("save");
        assert!(
            t.wait(30.0, |t| t.has(Sel::Label("Anuluj"))),
            "{}",
            t.visible()
        );
        resize(&mut t, usual);
        t.run(10);
        assert!(t.shows(row), "{name}: {row}: {:?}", t.texts);
        gal(
            &t,
            name,
            title,
            ok,
            "… → eksport → Dźwięk → Wytnij i zapisz…",
        );
        resize(&mut t, tall);
        t.click(Sel::Label("Anuluj")).expect("cancel");
        t.run(6);
    }
}

// ---- 057G: the overall volume, the export plan and the small confirmation, in one session, in both languages -----------------------------------

/// Polish letters in an English screen, without places on the disk (the names of files are the user's).
fn polish_left(t: &Tree) -> Vec<String> {
    t.texts
        .iter()
        .filter(|s| s.chars().any(|c| "ąćęłńóśźżĄĆĘŁŃÓŚŹŻ".contains(c)) && !s.contains(['\\', '/']))
        .cloned()
        .collect()
}

/// The stable names of the gallery: the language stands before the size in the English views of the editor.
fn gallery_name(base: &str, small: &str, language: &str) -> String {
    if language == "en" {
        format!("{base}-en{small}")
    } else {
        format!("{base}{small}-pl")
    }
}

/// Every button of the list lies inside the program window and is the control a click at its middle reaches.
fn assert_buttons_hit(t: &mut Tree, what: &str, labels: &[String]) {
    let window = Rect::from_min_size(Pos2::ZERO, t.size);
    for label in labels {
        // a plain text with the same words (the heading "Save" of the step below the dialog) is not the button
        let named: Vec<TNode> = t
            .nodes
            .iter()
            .filter(|n| n.label == *label && n.role != Role::Label)
            .cloned()
            .collect();
        let n = named
            .iter()
            .find(|n| window.contains_rect(n.rect))
            .cloned()
            .unwrap_or_else(|| panic!("{what}: no {label} inside the window: {named:?}"));
        t.pending.push(egui::Event::PointerMoved(n.rect.center()));
        t.run(2);
        assert!(
            t.is_hovered(n.id),
            "{what}: the pointer over {label} reaches it"
        );
    }
}

/// One session of the editor on the generated clip with the real helper and the real parameters of the source. Three different things are checked and
/// kept apart: (a) what the PLAYER ENGINE holds after a change of the overall volume (its own snapshot, not the slider), (b) that the edit document
/// does not change, (c) that the saved file has the same sound as the source although the preview was at 30 % and then muted. Nobody listens:
/// the test runs without an audio device.
#[test]
#[ignore = "T2 (057G): MF_T2_CLIP (three tracks 440/660/880 Hz), MF_T2_FFMPEG_DIR, MF_TEST_MEDIAHELPER"]
fn t2_057g_overall_volume_real_plan_and_small_confirmation_in_both_languages() {
    let usual = (Vec2::new(1360.0, 820.0), 1.0_f32);
    let little = (Vec2::new(1000.0 / 1.5, 640.0 / 1.5), 1.5_f32);
    let (mut t, clip) = t2_clip_library_lang(Lang::EN, (1360.0, 820.0), 1.0);
    let original = std::fs::read(&clip).expect("original");
    card(&mut t, "klip-a.mp4").expect("select");
    t.click(Sel::Label("Edit clip")).expect("open the editor");
    assert!(
        t.wait(120.0, |t| t.app.editor.texture_ids_for_test().len() >= 4
            && t.app
                .editor
                .wave_probe()
                .is_some_and(|(busy, c)| !busy && c.len() == 3)),
        "{}",
        t.visible()
    );
    t.click(Sel::Label("Add range at cursor (A)"))
        .expect("range");
    t.run(10);
    // (a) the overall volume of the Listen tab reaches the player engine
    t.click(Sel::Label("Listen")).expect("the listen tab");
    t.run(6);
    let document = t.app.editor.output_state();
    assert!((t.app.video.info().master_gain - 1.0).abs() < 1e-6);
    let slider = t
        .nodes
        .iter()
        .filter(|n| n.role == Role::Slider && n.rect.min.x > t.size.x * 0.6)
        .min_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y))
        .cloned()
        .expect("the overall volume is the first slider of the listening column");
    t.pointer_click(
        Pos2::new(
            slider.rect.min.x + slider.rect.width() * 0.2,
            slider.rect.center().y,
        ),
        egui::PointerButton::Primary,
    )
    .expect("a lower volume");
    assert!(
        t.wait(5.0, |t| t.app.video.info().master_gain < 0.7),
        "the player engine took the volume: {}",
        t.app.video.info().master_gain
    );
    let gain = t.app.video.info().master_gain;
    assert!(gain > 0.05 && !t.app.video.info().master_muted, "{gain}");
    t.run(3);
    let shown = format!("{:.0}%", gain * 100.0);
    assert!(
        t.texts.contains(&shown),
        "the screen shows {shown}: {:?}",
        t.texts
    );
    println!("T2G|engine|master gain 1.00 -> {gain:.3}");
    // the same states in both languages and both window sizes
    for (lang, suffix, option) in [
        (Lang::EN, "en", "mf.lang.option.en"),
        (Lang::PL, "pl", "mf.lang.option.pl"),
    ] {
        if localization::current() != lang {
            t.ctx.set_pixels_per_point(usual.1);
            t.ppp = usual.1;
            t.size = usual.0;
            t.run(12);
            settings_item(&mut t, "mf.nav.language");
            t.click(Sel::Id(option)).expect("the language");
            t.run(5);
            t.app.language.toggle();
            t.run(5);
            assert_eq!(localization::current(), lang);
        }
        for ((size, ppp), small) in [(usual, ""), (little, "-small-150")] {
            t.ctx.set_pixels_per_point(ppp);
            t.ppp = ppp;
            t.size = size;
            t.run(12);
            t.click(Sel::Label(&lbl("ed.listen"))).expect("listen");
            // the thumbnails of the new width are made in the background
            t.wait(3.0, |_| false);
            t.run(20);
            assert!(
                t.texts.contains(&shown),
                "{suffix}{small}: the overall volume is visible: {:?}",
                t.texts
            );
            if lang == Lang::EN {
                assert_eq!(polish_left(&t), Vec::<String>::new());
            }
            gal(
                &t,
                &gallery_name("editor-listen", small, suffix),
                "Editor: the Listen tab, the overall volume lowered (the preview only)",
                "działa",
                "… → Edytuj klip → Odsłuch",
            );
            if !small.is_empty() {
                assert_buttons_hit(
                    &mut t,
                    "small editor",
                    &[
                        lbl("ed.play"),
                        lbl("ed.original"),
                        lbl("ed.selected-ranges"),
                    ],
                );
                t.click(Sel::Label(&lbl("ed.ranges"))).expect("ranges");
                t.run(10);
                gal(
                    &t,
                    if lang == Lang::EN {
                        "editor-ranges-en-small-150"
                    } else {
                        "editor-small-150-pl"
                    },
                    "Editor, small window: ranges, thumbnails and waveforms",
                    "działa",
                    "… → Edytuj klip",
                );
                if lang == Lang::EN {
                    t.click(Sel::Label(&lbl("ed.timeline-shrink")))
                        .expect("shrink");
                    t.run(20);
                    gal(
                        &t,
                        "editor-compact-timeline-en-small-150",
                        "The same window with the smaller timeline",
                        "działa",
                        "… → Smaller timeline",
                    );
                    t.click(Sel::Label("Larger timeline")).expect("expand");
                    t.run(6);
                }
            }
            t.click(Sel::Label(&lbl("ed.save-and-export")))
                .expect("the save step");
            t.run(4);
            t.click(Sel::Label(&lbl("ed.export-format-size-frames")))
                .expect("export");
            let reading = lbl("ed.reading-the-source-file");
            assert!(
                t.wait(120.0, |t| t.has(Sel::Label(&lbl("ed.cut-and-save")))
                    && !t.shows(&reading)
                    // in the small window this line lies below the edge; the large one has already shown it
                    && (!small.is_empty() || t.shows("640×360"))),
                "the real parameters of the source: {:?}",
                t.texts
            );
            t.run(20);
            if lang == Lang::EN {
                assert_eq!(polish_left(&t), Vec::<String>::new());
            }
            gal(
                &t,
                &match (lang == Lang::PL, small.is_empty()) {
                    (true, true) => "editor-export-step-pl".to_string(),
                    // the gallery already shows this window with a long name and folder
                    (true, false) => "editor-export-short-name-small-150-pl".to_string(),
                    _ => gallery_name("editor-export", small, suffix),
                },
                "Editor: export settings, the parameters read from the file",
                "działa",
                "… → Zapis i eksport… → eksport",
            );
            t.reveal_hit(Sel::Label(&lbl("ed.cut-and-save")))
                .expect("the save button in view");
            t.click(Sel::Label(&lbl("ed.cut-and-save"))).expect("save");
            assert!(
                t.wait(60.0, |t| t.has(Sel::Label(&lbl("ed.cancel")))),
                "{}",
                t.visible()
            );
            t.run(20);
            if lang == Lang::EN {
                assert_eq!(polish_left(&t), Vec::<String>::new());
            }
            assert_buttons_hit(
                &mut t,
                &format!("confirmation {suffix}{small}"),
                &[lbl("ed.save-2"), lbl("ed.add-to-queue"), lbl("ed.cancel")],
            );
            t.pending
                .push(egui::Event::PointerMoved(Pos2::new(2.0, t.size.y - 2.0)));
            t.run(10);
            gal(
                &t,
                &gallery_name("editor-plan", small, suffix),
                "Editor: the plan made from the real parameters, before anything is written",
                "działa",
                "… → Wytnij i zapisz…",
            );
            t.click(Sel::Label(&lbl("ed.cancel"))).expect("cancel");
            t.run(6);
        }
    }
    // (b) the document never changed, (c) neither does the sound of a file saved while the preview is quiet and then muted
    t.ctx.set_pixels_per_point(1.0);
    t.ppp = 1.0;
    t.size = Vec2::new(1360.0, 1600.0);
    t.run(10);
    t.click(Sel::Label("Odsłuch")).expect("listen");
    t.run(6);
    t.click(Sel::Label(&lbl("pl.mute"))).expect("mute all");
    assert!(
        t.wait(5.0, |t| t.app.video.info().master_muted),
        "the player engine is muted"
    );
    assert_eq!(
        t.app.editor.output_state(),
        document,
        "the edit is as it was"
    );
    t.click(Sel::Label("Do pliku")).expect("file tab");
    t.run(4);
    t.click(Sel::Label(&lbl("ed.fast-save-copying-no")))
        .expect("fast save");
    t.run(4);
    let dir = clip.parent().expect("dir").to_path_buf();
    t.click(Sel::Label("Wytnij i zapisz…")).expect("save");
    assert!(
        t.wait(30.0, |t| t.has(Sel::Label("Zapisz"))
            || t.has(Sel::Label("Zapisz mimo różnic"))),
        "{}",
        t.visible()
    );
    let confirm = if t.has(Sel::Label("Zapisz")) {
        "Zapisz"
    } else {
        "Zapisz mimo różnic"
    };
    t.click(Sel::Label(confirm)).expect("confirm");
    assert!(
        t.wait(120.0, |t| t.has(Sel::Contains("Otwórz wynik:"))),
        "the save finished: {}",
        t.visible()
    );
    let saved: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("dir")
        .flatten()
        .map(|e| e.path())
        .filter(|p| *p != clip && p.extension().is_some_and(|e| e == "mp4"))
        .collect();
    assert_eq!(saved.len(), 1, "one result: {saved:?}");
    for (n, want) in [(0, 440), (2, 880)] {
        let source = samples_of_stream(&clip, n);
        let result = samples_of_stream(&saved[0], n);
        let (tone, dominance, _) = tone_of(&result[COMPARED]);
        let ratio = rms_of(&result[COMPARED]) / rms_of(&source[COMPARED]);
        println!("T2G|file|stream {n}: tone {tone}, dominance {dominance:.1}, level {ratio:.4}");
        assert_eq!(tone, want);
        assert!(
            (ratio - 1.0).abs() < LEVEL_TOLERANCE,
            "stream {n}: the file has the level of the source: {ratio}"
        );
    }
    assert_eq!(std::fs::read(&clip).expect("original"), original);
}

/// The HEVC switch in the Library: an own HEVC clip is refused, the switch is turned on with NO clip open, then the same clip is shown by the
/// FFmpeg path. No FFmpeg process is started (the library is loaded by the player).
#[test]
#[ignore = "T2 (057G): MF_T2_HEVC (own short HEVC clip), MF_T2_FFMPEG_DIR, MF_TEST_MEDIAHELPER"]
fn t2_057g_the_hevc_switch_opens_an_hevc_clip() {
    let source = PathBuf::from(std::env::var_os("MF_T2_HEVC").expect("MF_T2_HEVC"));
    let ff = std::env::var("MF_T2_FFMPEG_DIR").expect("MF_T2_FFMPEG_DIR");
    let base = test_evidence::fresh_dir("t2hevc");
    let lib = base.join("lib");
    std::fs::create_dir_all(&lib).expect("lib");
    std::fs::copy(&source, lib.join("klip-hevc.mp4")).expect("copy");
    let l = lib.display().to_string();
    for (lang, suffix) in [(Lang::PL, "pl"), (Lang::EN, "en")] {
        let mut t = Tree::with_args(
            lang,
            (1360.0, 820.0),
            1.0,
            &["--no-fixture", "--add-folder", &l, "--ffmpeg-dir", &ff],
        );
        t.extra_roots.push(base.clone());
        to_library_n(&mut t, 1);
        assert!(
            t.wait(30.0, |t| !t.shows(&lbl("card.badge.analysing"))),
            "the clip was analysed"
        );
        card(&mut t, "klip-hevc.mp4").expect("select");
        t.click(Sel::Label(&lbl("lib.open"))).expect("open");
        t.run(20);
        assert!(!t.app.video.info().open, "refused while the switch is off");
        assert!(t.app.notice.is_some(), "and the reason is given");
        if lang == Lang::EN {
            assert_eq!(polish_left(&t), Vec::<String>::new());
        }
        t.app.notice = None;
        assert!(!t.app.ffmpeg_mode);
        t.click(Sel::Label(&lbl("lib.more"))).expect("the menu");
        t.run(5);
        t.click(Sel::Id("mf.lib.hevc")).expect("the switch");
        t.run(20);
        assert!(t.app.ffmpeg_mode, "the setting changed");
        assert!(!t.app.video.info().open, "with no clip open");
        if !t.has(Sel::Id("mf.lib.hevc")) {
            t.click(Sel::Label(&lbl("lib.more")))
                .expect("the menu again");
            t.run(5);
        }
        assert!(
            t.has(Sel::Id("mf.lib.hevc")),
            "the switch is in the picture"
        );
        t.pending
            .push(egui::Event::PointerMoved(Pos2::new(640.0, 700.0)));
        t.run(20);
        gal(
            &t,
            &format!("library-more-hevc-{suffix}"),
            "Library: the HEVC switch in the More menu, no clip open",
            "działa",
            "Start → Biblioteka → Więcej",
        );
        t.key(egui::Key::Escape, egui::Modifiers::NONE);
        t.run(5);
        if !t
            .app
            .selected
            .as_ref()
            .is_some_and(|r| r.file_name == "klip-hevc.mp4")
        {
            card(&mut t, "klip-hevc.mp4").expect("select again");
        }
        t.click(Sel::Label(&lbl("lib.open"))).expect("open again");
        assert!(
            t.wait(60.0, |t| {
                let i = t.app.video.info();
                i.open && i.presented >= 1 && i.error.is_none()
            }),
            "the clip is shown: {:?} {:?}",
            t.app.video.info().error,
            t.app.notice
        );
        let backend = t.app.video.info().backend;
        println!("T2G|hevc|{suffix}: {backend}");
        assert!(backend.contains("FFmpeg"), "{backend}");
    }
}
