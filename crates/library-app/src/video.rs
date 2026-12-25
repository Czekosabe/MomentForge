//! Playback adapter of the library window (Phase 03-A): opens one clip at a time in the multitrack player (`player_mf::Session`: Media Foundation
//! video + one decoder per audio track + WASAPI shared-mode output, audio-master clock). One player thread owns the D3D11 device and the session;
//! it is created on first use, so the library window costs nothing until a clip is opened. The UI thread sends commands and reads the newest
//! converted frame from a single-slot mailbox; nothing here blocks the UI thread. A clip that cannot be played yields an explicit message, never a
//! panic or a hang; closing a session waits at most a few seconds and reports what had to be detached.
//!
//! Gate before the backend: the pure-std container probe (`media_core`) refuses damaged files and anything that is not H.264 before Media
//! Foundation sees the file (L-41: Media Foundation leaks a handle on unrecognised files; HEVC is not promised, see Phase 03-B plan).
//!
//! Audio: the default Windows render endpoint in shared mode; nothing here changes the Windows volume, the default device or any other app.
//! Benchmarks and `--no-audio` use a silent wall-time output instead.

use eframe::egui;
use localization::Msg;
use media_core::probe::{ProbeLimits, probe_file};
use playback_poc::clock::HNS_PER_S;
use playback_poc::media::Gpu;
use playback_poc::player::Event;
use player::{Binding, EngineState, TrackStatus};
use player_mf::{Backend, OpenOptions, OutputChoice, Session};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Commands from the UI thread.
#[derive(Debug)]
pub enum Cmd {
    /// Open a file; the preview is scaled to fit `max_out`. `tag` is echoed in the first frame.
    Open {
        /// File path.
        path: String,
        /// Largest preview size.
        max_out: (u32, u32),
        /// Tag.
        tag: u64,
        /// Explicitly chosen experimental FFmpeg build (folder with the pinned DLLs). `None` = the Media Foundation path (H.264 only). There is no
        /// fallback in either direction: a failing backend is reported as an error.
        ffmpeg: Option<std::path::PathBuf>,
        /// Audio start offsets (100 ns, by track order) known from the editor's container scan; the Media Foundation path does not report them.
        audio_offsets: Vec<Option<i64>>,
        /// The editor proved from the packet index that every key frame is a clean start: exact seeks skip the preroll (Task 020).
        closed_gop: bool,
    },
    /// Start or resume playing (from the beginning after the end).
    Play,
    /// Replaces the preview plan: spans `(start, end)` in 100 ns (half-open, chronological, disjoint) that the player plays one after another,
    /// skipping everything between them without playing it. An empty plan = play the original as it is.
    SetPlan(Vec<(i64, i64)>),
    /// Pause.
    Pause,
    /// Stop: pause and return to the start.
    Stop,
    /// Seek to `t` (100 ns units, exact frame); clamped to the verified range of the clip. `tag` is echoed in the frame that results.
    Seek {
        /// Target.
        t: i64,
        /// Tag.
        tag: u64,
    },
    /// FAST preview seek while the user drags (Task 020, L-142): shows the nearest random-access frame at or before `t` instead of decoding every
    /// frame up to `t`. The frame can be earlier than `t` (see [`SeekInfo::deviation_ms`]); an exact [`Cmd::Seek`] must follow when the drag ends.
    SeekPreview {
        /// Target.
        t: i64,
        /// Tag.
        tag: u64,
    },
    /// Gain (linear) and mute of one audio track.
    SetTrack {
        /// Track index in the order of `Info::tracks`.
        index: usize,
        /// Linear gain.
        gain: f32,
        /// Muted.
        muted: bool,
    },
    /// Master gain (linear) and mute (kept across clips).
    SetMaster {
        /// Linear gain.
        gain: f32,
        /// Muted.
        muted: bool,
    },
    /// Close the clip (the thread keeps the device).
    Close,
    /// Terminate the thread.
    Quit,
}

/// A converted frame handed to the UI.
#[derive(Debug)]
pub struct FrameOut {
    /// RGBA pixels.
    pub rgba: Vec<u8>,
    /// Size.
    pub size: (u32, u32),
    /// Tag of the command that caused it.
    pub tag: u64,
    /// When the frame was ready for the UI.
    pub ready: Instant,
}

/// One audio track as the UI shows it. The label is the container's name or a neutral "Ścieżka N"; no role is ever guessed.
#[derive(Debug, Clone)]
pub struct TrackUi {
    /// Name written by the recorder, or the neutral label.
    pub label: String,
    /// The number of the neutral label (1-based) when the recorder wrote no usable name: the interface words it in its own language.
    pub neutral: Option<usize>,
    /// Codec, channels and sample rate as the container states them.
    pub detail: Msg,
    /// The name was assigned by the measured order rule (cannot be verified from this file's metadata).
    pub by_rule: bool,
    /// The track could not be tied to its container entry: the neutral label is used.
    pub unverified: bool,
    /// None when the track plays; otherwise why it does not (failed, stalled, undecodable).
    pub problem: Option<Msg>,
    /// Linear gain.
    pub gain: f32,
    /// Muted.
    pub muted: bool,
}

/// State visible to the UI.
#[derive(Debug, Default, Clone)]
pub struct Info {
    /// A clip is open.
    pub open: bool,
    /// Playing.
    pub playing: bool,
    /// The clip reached its end.
    pub ended: bool,
    /// Last error text.
    pub error: Option<String>,
    /// Duration (s).
    pub duration_s: f64,
    /// Position (s): the audio-master clock.
    pub pos_s: f64,
    /// Source size.
    pub src_size: (u32, u32),
    /// Frames presented since the clip was opened.
    pub presented: u64,
    /// Frames dropped as late.
    pub dropped_late: u64,
    /// Frames the decoder delivered as GPU textures / in system memory.
    pub gpu_frames: u64,
    /// Frames in system memory (software path).
    pub sys_frames: u64,
    /// Open time on the player thread (ms).
    pub open_ms: f64,
    /// Frames replaced in the mailbox before the UI took them.
    pub mailbox_overwritten: u64,
    /// Audio tracks.
    pub tracks: Vec<TrackUi>,
    /// Master gain / mute.
    pub master_gain: f32,
    /// Master muted.
    pub master_muted: bool,
    /// Name of the output device in use ("cisza" without a device).
    pub audio_output: String,
    /// Explanation of how track names were bound, when it matters.
    pub audio_note: Option<Msg>,
    /// The device failed or could not be opened; playback is silent.
    pub audio_warning: Option<Msg>,
    /// p95 of |video − audio| at the presenter stage (ms).
    pub av_skew_p95_ms: f64,
    /// Threads that had to be detached when the previous clip was closed (a blocked native call).
    pub detached_on_close: u32,
    /// Which decoder backend the open clip uses ("Media Foundation" / "FFmpeg (eksperymentalny)"); empty when nothing is open.
    pub backend: String,
    /// Jumps over rejected parts made by the selection preview since the clip was opened.
    pub plan_jumps: u64,
    /// Result of the newest finished seek (what the decoder really delivered), for diagnostics and the benchmark (Task 020).
    pub last_seek: Option<SeekInfo>,
    /// Task 022 (L-150): set when the newest exact seek was refused (gradual-refresh stream, target beyond the bounded sequential decoding); the picture
    /// on screen is then NOT the requested frame.
    pub seek_notice: Option<Msg>,
    /// The requested time (s) of the seek that `seek_notice` is about (lets a measurement tell the newest seek from an older refusal).
    pub seek_refused_target_s: Option<f64>,
}

/// What the newest seek delivered (a copy of the player's `SeekReport` in seconds).
#[derive(Debug, Clone, PartialEq)]
pub struct SeekInfo {
    /// Requested time (s).
    pub target_s: f64,
    /// Time of the delivered frame (s); `None` when no frame was delivered.
    pub pts_s: Option<f64>,
    /// Frames decoded after the access point and dropped before the delivered one.
    pub skipped: u32,
    /// Decode-thread time from the request to the delivery (ms); the UI-side latency adds the audio sync, the hand-over and the upload.
    pub decode_ms: f64,
    /// `true` for a [`Cmd::SeekPreview`] (nearest access point), `false` for an exact seek.
    pub preview: bool,
}

/// Shared state.
#[derive(Debug, Default)]
pub struct Shared {
    slot: Mutex<Option<FrameOut>>,
    info: Mutex<Info>,
}

/// Why a clip cannot be played by the player, judged from the library's own metadata (no backend involved).
#[must_use]
pub fn unsupported_reason(video_codec: Option<&str>, damaged: bool) -> Option<Msg> {
    if damaged {
        return Some(Msg::new("open.damaged"));
    }
    match video_codec {
        Some("h264") => None,
        Some(c) => Some(Msg::new("open.codec").text("codec", c)),
        None => Some(Msg::new("open.no-video")),
    }
}

/// Handle owned by the UI.
#[derive(Debug)]
pub struct Video {
    ctx: egui::Context,
    tx: Option<Sender<Cmd>>,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
    audible: bool,
}

impl Video {
    /// Creates the handle; no thread and no GPU device yet. `audible = false` uses the silent output (benchmarks, `--no-audio`).
    #[must_use]
    pub fn new(ctx: egui::Context, audible: bool) -> Self {
        Self {
            ctx,
            tx: None,
            shared: Arc::new(Shared::default()),
            thread: None,
            audible,
        }
    }

    /// True once the player thread exists (and with it a D3D11 device).
    #[must_use]
    pub fn started(&self) -> bool {
        self.tx.is_some()
    }

    /// Sends a command, starting the player thread on the first `Open`.
    pub fn send(&mut self, c: Cmd) {
        if self.tx.is_none() {
            if !matches!(c, Cmd::Open { .. }) {
                return;
            }
            let (tx, rx) = channel::<Cmd>();
            let (s2, ctx, audible) = (Arc::clone(&self.shared), self.ctx.clone(), self.audible);
            match std::thread::Builder::new()
                .name("mf-lib-player".into())
                .spawn(move || run(&rx, &s2, &ctx, audible))
            {
                Ok(t) => {
                    self.thread = Some(t);
                    self.tx = Some(tx);
                }
                Err(e) => {
                    set_info(&self.shared, |i| {
                        i.error = Some(format!("nie można uruchomić wątku odtwarzacza: {e}"))
                    });
                    return;
                }
            }
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(c);
        }
    }

    /// Takes the newest frame.
    #[must_use]
    pub fn take_frame(&self) -> Option<FrameOut> {
        self.shared.slot.lock().ok().and_then(|mut s| s.take())
    }

    /// Copy of the info.
    #[must_use]
    pub fn info(&self) -> Info {
        self.shared
            .info
            .lock()
            .map(|i| i.clone())
            .unwrap_or_default()
    }

    /// Shuts the thread down and releases the device (used by the memory inventory: "after playback"). The wait is bounded.
    pub fn shutdown(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Cmd::Quit);
        }
        if let Some(t) = self.thread.take() {
            let t0 = Instant::now();
            while !t.is_finished() && t0.elapsed() < Duration::from_secs(8) {
                std::thread::sleep(Duration::from_millis(5));
            }
            if t.is_finished() {
                let _ = t.join();
            } // else: detached; the process is ending or the owner closes the window anyway
        }
        set_info(&self.shared, |i| *i = Info::default());
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn fit(src: (u32, u32), max: (u32, u32)) -> (u32, u32) {
    let s = (f64::from(max.0) / f64::from(src.0.max(1)))
        .min(f64::from(max.1) / f64::from(src.1.max(1)))
        .min(1.0);
    let even = |v: f64| (((v * s) as u32).max(2)) & !1;
    (even(f64::from(src.0)), even(f64::from(src.1)))
}

fn set_info(shared: &Shared, f: impl FnOnce(&mut Info)) {
    if let Ok(mut i) = shared.info.lock() {
        f(&mut i);
    }
}

struct Live {
    session: Session,
    tag: u64,
    /// A seek was issued and its report has not been published yet (`true` = the seek was a preview).
    seek_wait: Option<bool>,
}

struct State {
    sess: Option<Live>,
    playing: bool,
    buf: Vec<u8>,
    master: (f32, bool),
    last_refresh: Instant,
    audible: bool,
    /// Selection preview: spans (100 ns, half-open, chronological) played one after another; empty = the original.
    plan: Vec<(i64, i64)>,
    /// Time of the last jump (the position needs a moment to follow a seek; no second jump meanwhile).
    jump_at: Option<Instant>,
    jumps: u64,
}

/// What the selection preview does at position `pos` (100 ns). Same rule as `edit_core::edl::Document::preview_step`, on plain numbers because it
/// runs on the player thread every few milliseconds: inside a span keep playing; between spans continue at the next span's start (the rejected
/// part is never played); after the last span finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanStep {
    /// Keep playing (also: no plan).
    Stay,
    /// Seek to this position.
    Jump(i64),
    /// Nothing selected remains.
    Finish,
}

/// See [`PlanStep`].
#[must_use]
pub fn plan_step(plan: &[(i64, i64)], pos: i64) -> PlanStep {
    if plan.is_empty() || plan.iter().any(|&(s, e)| s <= pos && pos < e) {
        return PlanStep::Stay;
    }
    match plan.iter().find(|&&(s, _)| s > pos) {
        Some(&(s, _)) => PlanStep::Jump(s),
        None => PlanStep::Finish,
    }
}

/// Where "Play" has to START from instead of the current position (L-137, Task 018 S6c): `None` = an ordinary resume (a pause in the middle of the clip or
/// of a selected range is never rewound). The whole clip restarts from its beginning when the position is at its end (the natural end, or a seek/pause
/// there); the joined preview of the selected ranges restarts from the beginning of the FIRST range when nothing selected remains after the position.
#[must_use]
pub fn play_restart(plan: &[(i64, i64)], pos: i64, duration: i64) -> Option<i64> {
    const TAIL: i64 = HNS_PER_S / 4; // a position within the last 250 ms counts as "at the end"
    if plan.is_empty() {
        (duration > 0 && pos >= duration - TAIL).then_some(0)
    } else if plan_step(plan, pos) == PlanStep::Finish {
        plan.iter().map(|&(s, _)| s).min()
    } else {
        None
    }
}

/// What to open (the fields of [`Cmd::Open`], borrowed).
struct Target<'a> {
    path: &'a str,
    max_out: (u32, u32),
    tag: u64,
    ffmpeg: Option<&'a Path>,
    audio_offsets: &'a [Option<i64>],
    closed_gop: bool,
}

fn open_session(
    gpu: &Gpu,
    shared: &Shared,
    st: &State,
    target: &Target<'_>,
) -> Result<Live, String> {
    let Target {
        path,
        max_out,
        tag,
        ffmpeg,
        audio_offsets,
        closed_gop,
    } = *target;
    let t0 = Instant::now();
    // the gate: pure-std probe (hostile-input safe, bounded, time-limited) before the backend
    let meta = probe_file(Path::new(path), &ProbeLimits::default(), None)
        .map_err(|e| format!("plik nie przeszedł kontroli kontenera: {e}"))?;
    let video = meta.video.as_ref().ok_or("brak ścieżki wideo")?;
    // H.264 only on the Media Foundation path; the experimental FFmpeg backend was chosen explicitly by the caller (no silent fallback)
    if ffmpeg.is_none()
        && let Some(msg) = unsupported_reason(Some(&video.codec), false)
    {
        // the player thread does not know the language of the interface; its other errors are in Polish as well
        return Err(msg.render_in(localization::Lang::PL));
    }
    let src = (video.width.unwrap_or(1920), video.height.unwrap_or(1080));
    let out = fit(src, max_out);
    let duration_hint =
        i64::try_from(meta.duration_ms.unwrap_or(0)).unwrap_or(0) * (HNS_PER_S / 1000);
    let backend = match ffmpeg {
        Some(dir) => Backend::Ffmpeg(player_ffmpeg::FfmpegOptions {
            dir: dir.to_path_buf(),
            // a software decode would produce frames the GPU presenter cannot show: it is an explicit error, not a silent slow path
            hw: player_ffmpeg::HwMode::Required,
        }),
        None => Backend::MediaFoundation,
    };
    let backend_name = if ffmpeg.is_some() {
        "FFmpeg (eksperymentalny)"
    } else {
        "Media Foundation"
    };
    let opts = OpenOptions {
        backend,
        video_out: Some(out),
        rgba: true,
        output: if st.audible {
            OutputChoice::Default
        } else {
            OutputChoice::Silent
        },
        duration_hint,
        ..OpenOptions::default()
    };
    let mut session = Session::open(path, gpu, opts)?;
    if !audio_offsets.is_empty() {
        session.set_audio_start_offsets(audio_offsets, false);
    }
    // only ever ADDS a proof (the editor's index); it must not overwrite the one `Session::open` derived from the container
    if closed_gop {
        session.set_closed_gop(true);
    }
    session.set_master_gain(st.master.0);
    session.set_master_muted(st.master.1);
    set_info(shared, |i| {
        *i = Info {
            open: true,
            duration_s: session.duration() as f64 / HNS_PER_S as f64,
            src_size: src,
            open_ms: t0.elapsed().as_secs_f64() * 1e3,
            master_gain: st.master.0,
            master_muted: st.master.1,
            backend: backend_name.to_string(),
            ..Info::default()
        };
    });
    Ok(Live {
        session,
        tag,
        seek_wait: None,
    })
}

fn track_ui(session: &Session) -> Vec<TrackUi> {
    let snap = session.snapshot();
    snap.tracks
        .iter()
        .zip(snap.engine.tracks.iter())
        .map(|(t, e)| TrackUi {
            label: t.label(),
            neutral: (!t.binding.name_allowed()
                || t.name.as_deref().is_none_or(|n| n.trim().is_empty()))
            .then_some(t.ordinal + 1),
            detail: Msg::new("pl.track.detail")
                .text("codec", t.codec.clone())
                .num("channels", i64::from(t.channels))
                .num("rate", i64::from(t.sample_rate)),
            by_rule: matches!(t.binding, Binding::Rule(_)),
            unverified: matches!(t.binding, Binding::Unverified(_)),
            problem: match &e.status {
                TrackStatus::Ready | TrackStatus::Ended => None,
                TrackStatus::Failed(why) => {
                    Some(Msg::new("pl.track.failed").sub("why", engine_reason(why)))
                }
                TrackStatus::Stalled => Some(Msg::new("pl.track.stalled")),
            },
            gain: e.gain,
            muted: e.muted,
        })
        .collect()
}

/// The name of the audio output in the language of the interface: only the two silent outputs have words of their own, a device keeps its name.
#[must_use]
pub fn output_name(raw: &str) -> String {
    match raw {
        "cisza" => localization::t("pl.output.silent"),
        "cisza (urządzenie niedostępne)" => localization::t("pl.output.silent-failed"),
        name => name.to_string(),
    }
}

/// The name of the decoder backend in the language of the interface ("Media Foundation" is a name).
#[must_use]
pub fn backend_name(raw: &str) -> String {
    if raw == "FFmpeg (eksperymentalny)" {
        localization::t("pl.backend.ffmpeg")
    } else {
        raw.to_string()
    }
}

/// A reason given by the player engine in Polish, as a message; what the system or a library said after the colon stays as it is.
fn engine_reason(raw: &str) -> Msg {
    if raw == "brak ścieżek audio" {
        Msg::new("pl.why.no-audio")
    } else if let Some(e) = raw.strip_prefix("metadane kontenera niedostępne: ") {
        Msg::new("pl.why.no-metadata").text("why", e)
    } else if let Some(e) = raw.strip_prefix("nie można zdekodować ścieżki: ") {
        Msg::new("pl.why.not-decoded").text("why", e)
    } else {
        Msg::new("pl.why.other").text("why", raw)
    }
}

/// How the track names were tied to the streams, as a message (None = nothing the user has to know).
fn binding_message(note: &str) -> Option<Msg> {
    if let Some(why) = note.strip_prefix("nazwy ścieżek nie są pokazane: ") {
        return Some(Msg::new("pl.binding.hidden").sub("why", engine_reason(why)));
    }
    note.contains("reguły")
        .then(|| Msg::new("pl.binding.by-rule"))
}

/// Publishes position, transport state and the track list (cheap; called at most ~10 times a second and after commands).
fn refresh_info(shared: &Shared, live: &Live, gpu: &Gpu, jumps: u64) {
    let snap = live.session.snapshot();
    let tracks = track_ui(&live.session);
    crate::sample_vram(gpu);
    set_info(shared, |i| {
        i.pos_s = snap.engine.position as f64 / HNS_PER_S as f64;
        i.playing = live.session.is_playing();
        i.ended = snap.ended || snap.engine.state == EngineState::Ended;
        i.presented = snap.presented;
        i.dropped_late = snap.dropped_late;
        i.tracks = tracks;
        i.master_gain = snap.engine.master_gain;
        i.master_muted = snap.engine.master_muted;
        i.audio_output = snap.engine.output.clone();
        i.audio_note = binding_message(&snap.binding_note);
        i.audio_warning = snap
            .output_error
            .clone()
            .map(|e| Msg::new("pl.output.unavailable").text("why", e))
            .or_else(|| {
                snap.engine
                    .output_degraded
                    .then(|| Msg::new("pl.output.stopped"))
            });
        i.av_skew_p95_ms = snap.av_skew.p95_abs_ms;
        i.plan_jumps = jumps;
        let refused = live
            .session
            .seek_report()
            .filter(|r| r.outcome == player::SeekOutcome::ExactUnavailable);
        // shown next to the picture when an exact seek was refused (L-150): the user must not take the old picture for the requested frame
        i.seek_notice = refused.map(|_| Msg::new("pl.exact-unavailable"));
        i.seek_refused_target_s = refused.map(|r| r.target as f64 / HNS_PER_S as f64);
    });
}

fn close_live(st: &mut State, shared: &Shared, gpu: &Gpu) {
    if let Some(l) = st.sess.take() {
        let rep = l.session.close(Duration::from_secs(3));
        let detached = rep.audio.detached + usize::from(rep.video_detached);
        set_info(shared, |i| {
            i.detached_on_close = u32::try_from(detached).unwrap_or(u32::MAX);
        });
    }
    gpu.flush();
    st.playing = false;
}

/// Handles one command; `true` = quit.
fn handle(c: Cmd, gpu: &Gpu, shared: &Shared, ctx: &egui::Context, st: &mut State) -> bool {
    match c {
        Cmd::Quit => {
            close_live(st, shared, gpu);
            return true;
        }
        Cmd::Open {
            path,
            max_out,
            tag,
            ffmpeg,
            audio_offsets,
            closed_gop,
        } => {
            close_live(st, shared, gpu);
            set_info(shared, |i| *i = Info::default());
            st.plan.clear();
            st.jump_at = None;
            st.jumps = 0;
            match open_session(
                gpu,
                shared,
                st,
                &Target {
                    path: &path,
                    max_out,
                    tag,
                    ffmpeg: ffmpeg.as_deref(),
                    audio_offsets: &audio_offsets,
                    closed_gop,
                },
            ) {
                Ok(mut l) => {
                    if ffmpeg.is_some() {
                        // the FFmpeg source delivers no picture until it is asked to: show the first frame like the Media Foundation path does
                        l.session.seek(0, true);
                    }
                    refresh_info(shared, &l, gpu, 0);
                    st.sess = Some(l);
                }
                Err(e) => set_info(shared, |i| i.error = Some(e)),
            }
            ctx.request_repaint();
        }
        Cmd::Play => {
            if let Some(l) = st.sess.as_mut() {
                if let Some(to) = play_restart(&st.plan, l.session.position(), l.session.duration())
                {
                    l.session.seek(to, true);
                    st.jump_at = Some(Instant::now()); // the plan check waits a moment so the restart is not undone
                }
                l.session.play();
                st.playing = true;
                refresh_info(shared, l, gpu, st.jumps);
            }
        }
        Cmd::SetPlan(plan) => {
            st.plan = plan;
            st.jump_at = None;
        }
        Cmd::Pause => {
            if let Some(l) = st.sess.as_mut() {
                l.session.pause();
                refresh_info(shared, l, gpu, st.jumps);
            }
            st.playing = false;
        }
        Cmd::Stop => {
            if let Some(l) = st.sess.as_mut() {
                l.session.stop();
                refresh_info(shared, l, gpu, st.jumps);
            }
            st.playing = false;
        }
        Cmd::Seek { t, tag } => {
            if let Some(l) = st.sess.as_mut() {
                l.session.seek(t, true);
                l.tag = tag;
                l.seek_wait = Some(false);
                refresh_info(shared, l, gpu, st.jumps);
            }
        }
        Cmd::SeekPreview { t, tag } => {
            if let Some(l) = st.sess.as_mut() {
                l.session.seek(t, false);
                l.tag = tag;
                l.seek_wait = Some(true);
                refresh_info(shared, l, gpu, st.jumps);
            }
        }
        Cmd::SetTrack { index, gain, muted } => {
            if let Some(l) = st.sess.as_mut() {
                l.session.set_track_gain(index, gain);
                l.session.set_track_muted(index, muted);
                refresh_info(shared, l, gpu, st.jumps);
            }
        }
        Cmd::SetMaster { gain, muted } => {
            st.master = (gain, muted);
            if let Some(l) = st.sess.as_mut() {
                l.session.set_master_gain(gain);
                l.session.set_master_muted(muted);
                refresh_info(shared, l, gpu, st.jumps);
            }
        }
        Cmd::Close => {
            close_live(st, shared, gpu);
            set_info(shared, |i| *i = Info::default());
            ctx.request_repaint();
        }
    }
    false
}

/// Collapses ADJACENT seek commands to the newest one (Task 020, L-142): while the user drags, requests arrive faster than the decoder answers, and a
/// seek that is immediately superseded must not even be started (it would reposition the audio engine and the decoder for nothing). Seeks separated
/// by any other command are kept, so the order of effects (for example "seek, play") never changes.
fn coalesce_seeks(cmds: Vec<Cmd>) -> Vec<Cmd> {
    let mut out: Vec<Cmd> = Vec::with_capacity(cmds.len());
    for c in cmds {
        let is_seek = matches!(c, Cmd::Seek { .. } | Cmd::SeekPreview { .. });
        if is_seek
            && out
                .last()
                .is_some_and(|l| matches!(l, Cmd::Seek { .. } | Cmd::SeekPreview { .. }))
        {
            out.pop();
        }
        out.push(c);
    }
    out
}

fn run(rx: &Receiver<Cmd>, shared: &Shared, ctx: &egui::Context, audible: bool) {
    let gpu = match Gpu::new(None) {
        Ok(g) => g,
        Err(e) => {
            set_info(shared, |i| i.error = Some(format!("GPU: {e}")));
            ctx.request_repaint();
            return;
        }
    };
    let mut st = State {
        sess: None,
        playing: false,
        buf: Vec::new(),
        master: (1.0, false),
        last_refresh: Instant::now(),
        audible,
        plan: Vec::new(),
        jump_at: None,
        jumps: 0,
    };
    loop {
        let mut queued = Vec::new();
        let mut gone = false;
        loop {
            match rx.try_recv() {
                Ok(c) => queued.push(c),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    gone = true;
                    break;
                }
            }
        }
        for c in coalesce_seeks(queued) {
            if handle(c, &gpu, shared, ctx, &mut st) {
                return;
            }
        }
        if gone {
            return;
        }
        let busy = st.sess.as_ref().is_some_and(|l| l.session.wants_pump());
        if !busy {
            // nothing to decode: block on the command channel (no spinning); keep the position/tracks fresh at a low rate
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(c) => {
                    if handle(c, &gpu, shared, ctx, &mut st) {
                        return;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if let Some(l) = st.sess.as_mut() {
                        // the engine may report a failing device or a track problem while paused
                        let _ = l.session.pump(Duration::from_millis(1), false);
                        refresh_info(shared, l, &gpu, st.jumps);
                        ctx.request_repaint();
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
            continue;
        }
        let Some(l) = st.sess.as_mut() else { continue };
        let playing = l.session.is_playing();
        // selection preview: leave the rejected parts without playing them (checked every few milliseconds on this thread, not once per UI frame)
        if playing
            && !st.plan.is_empty()
            && st
                .jump_at
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(250))
        {
            match plan_step(&st.plan, l.session.position()) {
                PlanStep::Stay => {}
                PlanStep::Jump(to) => {
                    l.session.seek(to, true);
                    st.jump_at = Some(Instant::now());
                    st.jumps += 1;
                }
                PlanStep::Finish => {
                    l.session.pause();
                    st.playing = false;
                    refresh_info(shared, l, &gpu, st.jumps);
                    ctx.request_repaint();
                    continue;
                }
            }
        }
        match l
            .session
            .pump(Duration::from_millis(if playing { 4 } else { 15 }), playing)
        {
            Ok(Event::Presented { ts, .. }) => {
                let _ = ts;
                if let Some(preview) = l.seek_wait
                    && let Some(rep) = l.session.seek_report()
                {
                    l.seek_wait = None;
                    set_info(shared, |i| {
                        i.last_seek = Some(SeekInfo {
                            target_s: rep.target as f64 / HNS_PER_S as f64,
                            pts_s: rep.frame_pts.map(|p| p as f64 / HNS_PER_S as f64),
                            skipped: rep.frames_skipped,
                            decode_ms: rep.elapsed_ms,
                            preview,
                        });
                    });
                }
                match l.session.read_back(&mut st.buf) {
                    Ok((w, h)) => {
                        let frame = FrameOut {
                            rgba: std::mem::take(&mut st.buf),
                            size: (w, h),
                            tag: l.tag,
                            ready: Instant::now(),
                        };
                        let mut overwritten = false;
                        if let Ok(mut slot) = shared.slot.lock() {
                            overwritten = slot.is_some();
                            if let Some(old) = slot.replace(frame) {
                                st.buf = old.rgba; // reuse the buffer of a frame the UI never took
                            }
                        }
                        if overwritten {
                            set_info(shared, |i| i.mailbox_overwritten += 1);
                        }
                        ctx.request_repaint();
                    }
                    Err(e) => set_info(shared, |i| i.error = Some(format!("odczyt klatki: {e}"))),
                }
            }
            Ok(_) => {}
            Err(e) => {
                set_info(shared, |i| i.error = Some(e));
                close_live(&mut st, shared, &gpu);
                ctx.request_repaint();
                continue;
            }
        }
        if let Some(l) = st.sess.as_ref()
            && st.last_refresh.elapsed() >= Duration::from_millis(100)
        {
            st.last_refresh = Instant::now();
            refresh_info(shared, l, &gpu, st.jumps);
            let ended = l.session.snapshot().ended;
            if ended {
                st.playing = false;
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Cmd, PlanStep, coalesce_seeks, fit, plan_step, play_restart, unsupported_reason};

    fn kinds(v: &[Cmd]) -> String {
        v.iter()
            .map(|c| match c {
                Cmd::Seek { t, .. } => format!("S{t}"),
                Cmd::SeekPreview { t, .. } => format!("P{t}"),
                Cmd::Play => "play".into(),
                Cmd::Pause => "pause".into(),
                _ => "?".into(),
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    /// L-142 (Task 020): adjacent seeks collapse to the newest one; seeks separated by another command keep their order.
    #[test]
    fn adjacent_seeks_collapse_and_order_is_kept() {
        let s = |t| Cmd::Seek { t, tag: 0 };
        let p = |t| Cmd::SeekPreview { t, tag: 0 };
        assert_eq!(kinds(&coalesce_seeks(vec![p(1), p(2), p(3)])), "P3");
        assert_eq!(
            kinds(&coalesce_seeks(vec![p(1), p(2), s(3)])),
            "S3",
            "the exact seek after the drag wins"
        );
        assert_eq!(
            kinds(&coalesce_seeks(vec![s(1), p(2)])),
            "P2",
            "the NEWEST request wins even when it is a preview"
        );
        assert_eq!(
            kinds(&coalesce_seeks(vec![s(1), Cmd::Play, s(2)])),
            "S1,play,S2",
            "a command between two seeks keeps both"
        );
        assert_eq!(
            kinds(&coalesce_seeks(vec![Cmd::Pause, p(1), p(2), Cmd::Play])),
            "pause,P2,play"
        );
        assert_eq!(kinds(&coalesce_seeks(Vec::new())), "");
    }

    /// L-137 (Task 018 S6c): Play at the end restarts; a plain resume never rewinds.
    #[test]
    fn play_restarts_after_the_end_and_resumes_a_pause_in_place() {
        const S: i64 = 10_000_000; // one second in 100 ns units
        let dur = 300 * S;
        // the whole clip: a pause in the middle (or near the beginning) is a plain resume
        assert_eq!(play_restart(&[], 0, dur), None);
        assert_eq!(play_restart(&[], 120 * S, dur), None);
        assert_eq!(
            play_restart(&[], dur - S, dur),
            None,
            "1 s before the end is still a resume"
        );
        // at the end (natural end, or a seek there) the clip restarts from its beginning
        assert_eq!(play_restart(&[], dur, dur), Some(0));
        assert_eq!(play_restart(&[], dur - S / 10, dur), Some(0));
        // an unknown duration never restarts (nothing to compare with)
        assert_eq!(play_restart(&[], 5 * S, 0), None);
        // the joined preview of the selected ranges [10 s, 20 s) and [30 s, 40 s)
        let plan = [(30 * S, 40 * S), (10 * S, 20 * S)]; // order must not matter
        assert_eq!(
            play_restart(&plan, 15 * S, dur),
            None,
            "paused inside a range: resume"
        );
        assert_eq!(
            play_restart(&plan, 25 * S, dur),
            None,
            "in the gap: the preview jumps on its own"
        );
        assert_eq!(
            play_restart(&plan, 0, dur),
            None,
            "before the first range: the preview jumps on its own"
        );
        assert_eq!(
            play_restart(&plan, 40 * S, dur),
            Some(10 * S),
            "after the last range: from the FIRST range"
        );
        assert_eq!(play_restart(&plan, dur, dur), Some(10 * S));
    }

    #[test]
    fn selection_preview_skips_rejected_parts_and_finishes_after_the_last_span() {
        let plan = [(10, 20), (30, 40)];
        assert_eq!(plan_step(&[], 5), PlanStep::Stay, "no plan = the original");
        assert_eq!(plan_step(&plan, 0), PlanStep::Jump(10));
        assert_eq!(plan_step(&plan, 10), PlanStep::Stay);
        assert_eq!(plan_step(&plan, 19), PlanStep::Stay);
        assert_eq!(
            plan_step(&plan, 20),
            PlanStep::Jump(30),
            "the end is exclusive: the rejected part starts here"
        );
        assert_eq!(plan_step(&plan, 25), PlanStep::Jump(30));
        assert_eq!(plan_step(&plan, 39), PlanStep::Stay);
        assert_eq!(plan_step(&plan, 40), PlanStep::Finish);
        assert_eq!(plan_step(&plan, 1000), PlanStep::Finish);
    }

    #[test]
    fn preview_fit_keeps_aspect_even_sizes_and_never_upscales() {
        assert_eq!(fit((1920, 1080), (960, 540)), (960, 540));
        assert_eq!(fit((3840, 2160), (960, 540)), (960, 540));
        assert_eq!(fit((640, 360), (960, 540)), (640, 360));
        let (w, h) = fit((1921, 1081), (960, 540));
        assert!(w % 2 == 0 && h % 2 == 0);
    }

    /// The engine words its notes in Polish and the interface recognises them. When the engine rewords one, this test fails instead of the English
    /// interface silently showing Polish.
    #[test]
    fn the_words_of_the_player_engine_have_an_english_version() {
        use super::{binding_message, engine_reason, output_name};
        let engine = concat!(
            include_str!("../../player-mf/src/lib.rs"),
            include_str!("../../player/src/engine.rs"),
            include_str!("../../player/src/sim.rs")
        );
        let english = |m: localization::Msg| m.render_in(localization::Lang::EN);
        for (words, key) in [
            ("brak ścieżek audio", "pl.why.no-audio"),
            ("metadane kontenera niedostępne: ", "pl.why.no-metadata"),
            ("nie można zdekodować ścieżki: ", "pl.why.not-decoded"),
        ] {
            assert!(engine.contains(words), "the engine still says {words:?}");
            assert_eq!(engine_reason(words).key, key);
            assert!(english(engine_reason(words)).is_ascii(), "{words}");
        }
        let hidden = "nazwy ścieżek nie są pokazane: ";
        let rule = "przypisanie wg zmierzonej reguły kolejności (parametry ścieżek identyczne)";
        assert!(engine.contains(hidden) && engine.contains(rule));
        let note = binding_message(&format!("{hidden}brak ścieżek audio")).expect("shown");
        assert_eq!(english(note), "track names are not shown: no audio tracks");
        assert!(binding_message(rule).is_some_and(|m| english(m).is_ascii()));
        assert!(binding_message("").is_none());
        localization::set_current(localization::Lang::EN);
        for silent in ["cisza", "cisza (urządzenie niedostępne)"] {
            assert!(engine.contains(&format!("\"{silent}\"")), "{silent}");
            assert!(output_name(silent).starts_with("silence"));
        }
        assert_eq!(
            output_name("Głośniki (USB)"),
            "Głośniki (USB)",
            "a device keeps its name"
        );
    }

    #[test]
    fn only_h264_is_promised_and_every_refusal_explains_itself() {
        assert!(unsupported_reason(Some("h264"), false).is_none());
        assert!(
            unsupported_reason(Some("hevc"), false)
                .map(|m| m.render_in(localization::Lang::PL))
                .is_some_and(|m| m.contains("hevc") && m.contains("H.264"))
        );
        assert!(
            unsupported_reason(Some("h264"), true)
                .map(|m| m.render_in(localization::Lang::PL))
                .is_some_and(|m| m.contains("uszkodzony"))
        );
        assert!(unsupported_reason(None, false).is_some());
    }
}
