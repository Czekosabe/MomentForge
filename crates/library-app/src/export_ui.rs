//! The export panel of the editor (Phase 05-A, Task 015): the choices of an export (format, picture size, frame rate, quality mode, audio) and the
//! request that follows from them. The model, the capability table and every check live in `export_core`; this file only draws the controls and keeps
//! what was typed. Nothing here blocks the UI thread: the facts of the source file (picture format, real frame rate) are read by a helper process on a
//! worker thread when the export kind is chosen for the first time.
//!
//! Texts shown to the user are Polish (the window's language); the code and comments are English.

use crate::editor_ui::{tr_ed, trf_ed};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{self, Color32};

use editor::exact::HelperTools;
use editor::export::{probe_environment, probe_streams, source_for_export};
use editor::save::Opened;
use export_core::caps::{Capabilities, Environment, Source};
use export_core::request::{
    AudioMode, Container, ExportRequest, FpsChoice, Preset, QualityMode, QualityProfile,
    ResolutionChoice, VideoCodec,
};
use export_core::units::ByteLimit;

const GREY: Color32 = crate::theme::TEXT_DIM;
const WARN: Color32 = crate::theme::WARNING;

/// Size units offered next to the number (the unit is part of the limit: 25 MB and 25 MiB differ by 4.86 %).
const UNITS: [&str; 4] = ["MB", "MiB", "GB", "GiB"];

enum Probe {
    /// Not asked for yet.
    Idle,
    /// A worker is reading the source file's facts.
    Running(Receiver<Result<(Source, Environment), String>>),
    /// The facts.
    Ready(Box<Source>),
    /// It could not be done (the reason).
    Failed(String),
}

/// Which quality mode is selected (the three modes make three different promises).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ModeSel {
    Preferred,
    Bitrate,
    MaxSize,
}

/// What was chosen in the export panel.
pub struct ExportPanel {
    request: ExportRequest,
    mode: ModeSel,
    profile: QualityProfile,
    bitrate_text: String,
    limit_text: String,
    limit_unit: usize,
    caps: Capabilities,
    probe: Probe,
}

impl Default for ExportPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ExportPanel {
    /// What the export will do with the sound (the File tab must not promise tracks an export leaves out).
    pub fn audio_mode(&self) -> export_core::request::AudioMode {
        self.request.audio_mode
    }

    /// The panel with the default request (H.264 + AAC in MP4, source size and rate, preferred quality).
    #[must_use]
    pub fn new() -> Self {
        ExportPanel {
            request: ExportRequest::default(),
            mode: ModeSel::Preferred,
            profile: QualityProfile::Balanced,
            bitrate_text: "8000".into(),
            limit_text: "25".into(),
            limit_unit: 0,
            caps: Capabilities::builtin(),
            probe: Probe::Idle,
        }
    }

    /// The source's facts, once they were read.
    #[must_use]
    pub fn source(&self) -> Option<&Source> {
        match &self.probe {
            Probe::Ready(s) => Some(s),
            _ => None,
        }
    }

    /// The capability table the panel offers choices from.
    #[must_use]
    pub fn caps(&self) -> &Capabilities {
        &self.caps
    }

    /// Starts reading the source's facts on a worker thread (once).
    pub fn ensure_probe(
        &mut self,
        ctx: &egui::Context,
        ffmpeg_dir: Option<PathBuf>,
        opened: &Arc<Opened>,
        input: PathBuf,
    ) {
        if !matches!(self.probe, Probe::Idle) {
            return;
        }
        let Some(dir) = ffmpeg_dir else {
            self.probe = Probe::Failed(tr_ed("ed.ffmpeg-is-not-configured-2"));
            return;
        };
        let (tx, rx) = channel();
        let (opened, ctx2) = (Arc::clone(opened), ctx.clone());
        let spawned = std::thread::Builder::new()
            .name("mf-export-probe".into())
            .spawn(move || {
                let r = HelperTools::verify(&dir).and_then(|tools| {
                    let streams = probe_streams(&tools, &input, &|| false)?;
                    let source = source_for_export(&opened.prepared, &streams)?;
                    // what this computer really offers (encoders present / that start): read once, a few short helper runs
                    Ok((source, probe_environment(&tools)))
                });
                let _ = tx.send(r);
                ctx2.request_repaint();
            });
        self.probe = match spawned {
            Ok(_) => Probe::Running(rx),
            Err(e) => Probe::Failed(trf_ed("ed.the-file-s-parameters", &[&e])),
        };
    }

    /// Test seam: the facts a probe would have read, given by the test. Pictures made this way say that they are a simulation; no test of
    /// written files uses it.
    #[cfg(test)]
    pub fn set_probe_for_test(&mut self, source: Source, env: &Environment) {
        self.caps = Capabilities::builtin().resolve(env);
        self.probe = Probe::Ready(Box::new(source));
    }

    /// Collects the worker's answer.
    pub fn poll(&mut self) {
        let Probe::Running(rx) = &self.probe else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok((s, env))) => {
                self.caps = Capabilities::builtin().resolve(&env);
                self.probe = Probe::Ready(Box::new(s));
            }
            Ok(Err(e)) => self.probe = Probe::Failed(trf_ed("ed.the-source-file-s-2", &[&e])),
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.probe = Probe::Failed(tr_ed("ed.reading-the-file-s"));
            }
        }
    }

    /// The request that follows from the controls, or the reason a typed value cannot be used.
    pub fn build_request(&self) -> Result<ExportRequest, String> {
        let mut r = self.request.clone();
        r.quality = match self.mode {
            ModeSel::Preferred => QualityMode::Preferred(self.profile),
            ModeSel::Bitrate => QualityMode::TargetBitrate {
                video_kbps: self
                    .bitrate_text
                    .trim()
                    .parse()
                    .map_err(|_| tr_ed("ed.the-video-bitrate-must").to_string())?,
            },
            ModeSel::MaxSize => QualityMode::MaxSize(
                ByteLimit::parse(&format!(
                    "{} {}",
                    self.limit_text.trim(),
                    UNITS[self.limit_unit.min(UNITS.len() - 1)]
                ))
                .map_err(|e| trf_ed("ed.size-limit", &[&e.text(crate::editor_ui::msg_lang())]))?,
            ),
        };
        Ok(r)
    }

    fn apply_preset(&mut self, p: Preset) {
        self.request = p.request();
        self.mode = ModeSel::Preferred;
        if let QualityMode::Preferred(pr) = self.request.quality {
            self.profile = pr;
        }
    }

    /// Draws the controls. Disabled values are not offered: only what the capability table verified can be chosen, the rest is listed as unavailable.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr_ed("ed.presets"));
            for p in Preset::ALL {
                if ui.button(preset_name(p)).clicked() {
                    self.apply_preset(p);
                }
            }
            // a preset only fills the form below; whatever is changed afterwards makes the settings "own"
            let current = self.build_request().ok();
            let named = Preset::ALL
                .iter()
                .find(|p| current.as_ref() == Some(&p.request()))
                .map(|p| preset_name(*p));
            ui.colored_label(
                GREY,
                trf_ed(
                    "ed.settings-named",
                    &[&named.unwrap_or_else(|| tr_ed("ed.custom"))],
                ),
            );
        });
        match &self.probe {
            Probe::Idle => {}
            Probe::Running(_) => {
                ui.colored_label(GREY, tr_ed("ed.reading-the-source-file"));
            }
            Probe::Ready(s) => {
                ui.colored_label(
                    GREY,
                    trf_ed(
                        "ed.source-fps-bit",
                        &[
                            &s.video.width,
                            &s.video.height,
                            &s.video.codec,
                            &format!(
                                "{:.2}",
                                f64::from(s.video.fps.0) / f64::from(s.video.fps.1.max(1))
                            ),
                            &if s.video.variable_rate {
                                " (zmienna liczba klatek)"
                            } else {
                                ""
                            },
                            &s.video.bit_depth,
                        ],
                    ),
                );
            }
            Probe::Failed(e) => {
                ui.colored_label(WARN, e);
            }
        }
        // the encoder that would write the chosen codec (the first of the table for it)
        let enc = self
            .caps
            .encoders
            .iter()
            .find(|e| e.codec == self.request.video_codec);
        let bitrate_ok = enc.is_some_and(|e| e.bitrate.is_verified());
        let size_ok = enc.is_some_and(|e| e.max_size.is_verified());
        ui.horizontal_wrapped(|ui| {
            ui.label(tr_ed("ed.quality"));
            ui.radio_value(
                &mut self.mode,
                ModeSel::Preferred,
                tr_ed("ed.preferred-quality-the-size"),
            );
            if bitrate_ok {
                ui.radio_value(
                    &mut self.mode,
                    ModeSel::Bitrate,
                    tr_ed("ed.target-bitrate-approximate-size"),
                );
            }
            if size_ok {
                ui.radio_value(
                    &mut self.mode,
                    ModeSel::MaxSize,
                    tr_ed("ed.maximum-file-size-hard"),
                );
            }
            if !bitrate_ok || !size_ok {
                ui.colored_label(GREY, tr_ed("ed.target-bitrate-maximum-size"));
            }
        });
        match self.mode {
            ModeSel::Preferred => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr_ed("ed.profile"));
                    ui.radio_value(
                        &mut self.profile,
                        QualityProfile::High,
                        tr_ed("ed.profile-high"),
                    );
                    ui.radio_value(
                        &mut self.profile,
                        QualityProfile::Balanced,
                        tr_ed("ed.balanced"),
                    );
                    ui.radio_value(
                        &mut self.profile,
                        QualityProfile::Compact,
                        tr_ed("ed.profile-compact"),
                    );
                });
            }
            ModeSel::Bitrate => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr_ed("ed.video-bitrate-kbit-s-2"));
                    ui.add(egui::TextEdit::singleline(&mut self.bitrate_text).desired_width(80.0));
                    ui.colored_label(GREY, tr_ed("ed.a-target-not-a"));
                });
            }
            ModeSel::MaxSize => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr_ed("ed.maximum-size"));
                    ui.add(egui::TextEdit::singleline(&mut self.limit_text).desired_width(70.0));
                    for (i, u) in UNITS.iter().enumerate() {
                        ui.radio_value(&mut self.limit_unit, i, *u);
                    }
                    for mb in [10u32, 25, 50, 100] {
                        if ui.small_button(format!("{mb} MB")).clicked() {
                            self.limit_text = mb.to_string();
                            self.limit_unit = 0;
                        }
                    }
                    ui.colored_label(GREY, tr_ed("ed.mb-bytes-mib-bytes"));
                });
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(tr_ed("ed.sound"));
            for m in AudioMode::ALL {
                ui.radio_value(&mut self.request.audio_mode, m, audio_name(m));
            }
            ui.colored_label(
                GREY,
                match self.request.audio_mode {
                    AudioMode::Separate => tr_ed("ed.each-chosen-track-separately"),
                    AudioMode::Mix => tr_ed("ed.one-track-summed-from"),
                    AudioMode::None => tr_ed("ed.file-without-sound"),
                },
            );
        });
        if self.request.audio_mode != AudioMode::None {
            ui.horizontal_wrapped(|ui| {
                ui.label(if self.request.audio_mode == AudioMode::Mix {
                    tr_ed("ed.aac-mix")
                } else {
                    tr_ed("ed.aac-kbit-s-per")
                });
                ui.add(egui::Slider::new(&mut self.request.audio_kbps, 64..=320));
                ui.colored_label(GREY, tr_ed("ed.choice-and-volume-of"));
            });
        }
        // codec, container, size of the picture and frame rate: the choices most saves never touch
        egui::CollapsingHeader::new(tr_ed("ed.format-codec-resolution-and"))
            .id_salt("export-advanced")
            .default_open(false)
            .show(ui, |ui| {
                // container and codec: only what the table verified
                let mkv_ok = self
                    .caps
                    .container_allows(
                        Container::Matroska,
                        self.request.video_codec,
                        self.request.audio_codec,
                    )
                    .is_verified();
                let hevc_ok = self
                    .caps
                    .container_allows(
                        self.request.container,
                        VideoCodec::Hevc,
                        self.request.audio_codec,
                    )
                    .is_verified();
                let silent = self.request.audio_mode == export_core::request::AudioMode::None;
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr_ed("ed.format"));
                    ui.radio_value(&mut self.request.container, Container::Mp4, "MP4");
                    if mkv_ok {
                        ui.radio_value(&mut self.request.container, Container::Matroska, "MKV");
                    }
                    ui.label(tr_ed("ed.codec"));
                    ui.radio_value(
                        &mut self.request.video_codec,
                        VideoCodec::H264,
                        if silent { "H.264" } else { "H.264 + AAC" },
                    );
                    if hevc_ok {
                        ui.radio_value(
                            &mut self.request.video_codec,
                            VideoCodec::Hevc,
                            if silent { "HEVC" } else { "HEVC + AAC" },
                        );
                    }
                    if !mkv_ok || !hevc_ok {
                        ui.colored_label(GREY, tr_ed("ed.mkv-hevc-not-available"));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    // short lists are radio groups, not drop-downs: every choice is a named control (screen readers, UI automation; L-98)
                    ui.label(tr_ed("ed.resolution"));
                    let label = |c: ResolutionChoice| match c {
                        ResolutionChoice::Source => tr_ed("ed.as-in-the-source").to_string(),
                        ResolutionChoice::MaxHeight(h) => format!("do {h}p"),
                    };
                    ui.radio_value(
                        &mut self.request.resolution,
                        ResolutionChoice::Source,
                        label(ResolutionChoice::Source),
                    );
                    for h in [1080u32, 720, 480, 360] {
                        let c = ResolutionChoice::MaxHeight(h);
                        ui.radio_value(&mut self.request.resolution, c, label(c));
                    }
                    ui.separator();
                    ui.label(tr_ed("ed.frames-per-second"));
                    let flabel = |c: FpsChoice| match c {
                        FpsChoice::Source => tr_ed("ed.as-in-the-source").to_string(),
                        FpsChoice::AtMost(n) => trf_ed("ed.up-to-fps-constant", &[&n]),
                    };
                    ui.radio_value(
                        &mut self.request.fps,
                        FpsChoice::Source,
                        flabel(FpsChoice::Source),
                    );
                    for n in [60u32, 30] {
                        let c = FpsChoice::AtMost(n);
                        ui.radio_value(&mut self.request.fps, c, flabel(c));
                    }
                    ui.colored_label(GREY, tr_ed("ed.the-size-and-the"));
                });
            });
    }
}

/// The preset's name in the interface language (the engine's own names are Polish).
fn preset_name(p: Preset) -> String {
    match p {
        Preset::PreferredQuality => tr_ed("ed.preset-preferred"),
        Preset::CompactFile => tr_ed("ed.preset-compact"),
        other => other.label().to_string(),
    }
}

/// The audio mode's name in the interface language.
fn audio_name(m: AudioMode) -> String {
    match m {
        AudioMode::Separate => tr_ed("ed.audio-separate"),
        AudioMode::Mix => tr_ed("ed.audio-mix"),
        AudioMode::None => tr_ed("ed.audio-none"),
    }
}
