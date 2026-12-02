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
use media_core::probe::{ProbeLimits, probe_file};
use playback_poc::clock::HNS_PER_S;
use playback_poc::media::Gpu;
use playback_poc::player::Event;
use player::{Binding, EngineState, TrackStatus};
use player_mf::{OpenOptions, OutputChoice, Session};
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
    },
    /// Start or resume playing (from the beginning after the end).
    Play,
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
#[derive(Debug, Clone, Default)]
pub struct TrackUi {
    /// Name written by the recorder, or the neutral label.
    pub label: String,
    /// "aac · 2 kan. · 48000 Hz" (what the container states).
    pub detail: String,
    /// The name was assigned by the measured order rule (cannot be verified from this file's metadata).
    pub by_rule: bool,
    /// The track could not be tied to its container entry: the neutral label is used.
    pub unverified: bool,
    /// Empty when the track plays; otherwise why it does not (failed, stalled, undecodable).
    pub problem: String,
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
    pub audio_note: Option<String>,
    /// The device failed or could not be opened; playback is silent.
    pub audio_warning: Option<String>,
    /// p95 of |video − audio| at the presenter stage (ms).
    pub av_skew_p95_ms: f64,
    /// Threads that had to be detached when the previous clip was closed (a blocked native call).
    pub detached_on_close: u32,
}

/// Shared state.
#[derive(Debug, Default)]
pub struct Shared {
    slot: Mutex<Option<FrameOut>>,
    info: Mutex<Info>,
}

/// Why a clip cannot be played by the player, judged from the library's own metadata (no backend involved).
#[must_use]
pub fn unsupported_reason(video_codec: Option<&str>, damaged: bool) -> Option<String> {
    if damaged {
        return Some("Plik jest uszkodzony lub niekompletny — nie zostanie otwarty.".into());
    }
    match video_codec {
        Some("h264") => None,
        Some(c) => Some(format!(
            "Kodek wideo „{c}” nie jest obsługiwany przez odtwarzacz tej fazy (H.264 z dźwiękiem wielościeżkowym). Klip jest zindeksowany, ale nie można go tu odtworzyć; plan obsługi dalszych kodeków: Faza 03-B."
        )),
        None => Some(
            "Nie znaleziono ścieżki wideo albo kodek jest nieznany — odtwarzanie niemożliwe."
                .into(),
        ),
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
}

struct State {
    sess: Option<Live>,
    playing: bool,
    buf: Vec<u8>,
    master: (f32, bool),
    last_refresh: Instant,
    audible: bool,
}

fn open_session(
    gpu: &Gpu,
    shared: &Shared,
    st: &State,
    path: &str,
    max_out: (u32, u32),
    tag: u64,
) -> Result<Live, String> {
    let t0 = Instant::now();
    // the gate: pure-std probe (hostile-input safe, bounded, time-limited) before the backend
    let meta = probe_file(Path::new(path), &ProbeLimits::default(), None)
        .map_err(|e| format!("plik nie przeszedł kontroli kontenera: {e}"))?;
    let video = meta.video.as_ref().ok_or("brak ścieżki wideo")?;
    if let Some(msg) = unsupported_reason(Some(&video.codec), false) {
        return Err(msg);
    }
    let src = (video.width.unwrap_or(1920), video.height.unwrap_or(1080));
    let out = fit(src, max_out);
    let duration_hint =
        i64::try_from(meta.duration_ms.unwrap_or(0)).unwrap_or(0) * (HNS_PER_S / 1000);
    let opts = OpenOptions {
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
    let session = Session::open(path, gpu, opts)?;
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
            ..Info::default()
        };
    });
    Ok(Live { session, tag })
}

fn track_ui(session: &Session) -> Vec<TrackUi> {
    let snap = session.snapshot();
    snap.tracks
        .iter()
        .zip(snap.engine.tracks.iter())
        .map(|(t, e)| TrackUi {
            label: t.label(),
            detail: format!("{} · {} kan. · {} Hz", t.codec, t.channels, t.sample_rate),
            by_rule: matches!(t.binding, Binding::Rule(_)),
            unverified: matches!(t.binding, Binding::Unverified(_)),
            problem: match &e.status {
                TrackStatus::Ready | TrackStatus::Ended => String::new(),
                TrackStatus::Failed(why) => format!("nie gra: {why}"),
                TrackStatus::Stalled => "dekoder nie odpowiada (ścieżka pominięta)".into(),
            },
            gain: e.gain,
            muted: e.muted,
        })
        .collect()
}

/// Publishes position, transport state and the track list (cheap; called at most ~10 times a second and after commands).
fn refresh_info(shared: &Shared, live: &Live, gpu: &Gpu) {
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
        i.audio_note = Some(snap.binding_note.clone())
            .filter(|n| n.contains("nie są pokazane") || n.contains("reguły"));
        i.audio_warning = snap
            .output_error
            .clone()
            .map(|e| format!("urządzenie audio niedostępne ({e}) — odtwarzanie bez dźwięku"))
            .or_else(|| {
                snap.engine.output_degraded.then(|| {
                    "urządzenie audio przestało działać — odtwarzanie bez dźwięku".to_string()
                })
            });
        i.av_skew_p95_ms = snap.av_skew.p95_abs_ms;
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
        Cmd::Open { path, max_out, tag } => {
            close_live(st, shared, gpu);
            set_info(shared, |i| *i = Info::default());
            match open_session(gpu, shared, st, &path, max_out, tag) {
                Ok(l) => {
                    refresh_info(shared, &l, gpu);
                    st.sess = Some(l);
                }
                Err(e) => set_info(shared, |i| i.error = Some(e)),
            }
            ctx.request_repaint();
        }
        Cmd::Play => {
            if let Some(l) = st.sess.as_mut() {
                l.session.play();
                st.playing = true;
                refresh_info(shared, l, gpu);
            }
        }
        Cmd::Pause => {
            if let Some(l) = st.sess.as_mut() {
                l.session.pause();
                refresh_info(shared, l, gpu);
            }
            st.playing = false;
        }
        Cmd::Stop => {
            if let Some(l) = st.sess.as_mut() {
                l.session.stop();
                refresh_info(shared, l, gpu);
            }
            st.playing = false;
        }
        Cmd::Seek { t, tag } => {
            if let Some(l) = st.sess.as_mut() {
                l.session.seek(t, true);
                l.tag = tag;
                refresh_info(shared, l, gpu);
            }
        }
        Cmd::SetTrack { index, gain, muted } => {
            if let Some(l) = st.sess.as_mut() {
                l.session.set_track_gain(index, gain);
                l.session.set_track_muted(index, muted);
                refresh_info(shared, l, gpu);
            }
        }
        Cmd::SetMaster { gain, muted } => {
            st.master = (gain, muted);
            if let Some(l) = st.sess.as_mut() {
                l.session.set_master_gain(gain);
                l.session.set_master_muted(muted);
                refresh_info(shared, l, gpu);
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
    };
    loop {
        loop {
            match rx.try_recv() {
                Ok(c) => {
                    if handle(c, &gpu, shared, ctx, &mut st) {
                        return;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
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
                        refresh_info(shared, l, &gpu);
                        ctx.request_repaint();
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
            continue;
        }
        let Some(l) = st.sess.as_mut() else { continue };
        let playing = l.session.is_playing();
        match l
            .session
            .pump(Duration::from_millis(if playing { 4 } else { 15 }), playing)
        {
            Ok(Event::Presented { ts, .. }) => {
                let _ = ts;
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
            refresh_info(shared, l, &gpu);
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
    use super::{fit, unsupported_reason};

    #[test]
    fn preview_fit_keeps_aspect_even_sizes_and_never_upscales() {
        assert_eq!(fit((1920, 1080), (960, 540)), (960, 540));
        assert_eq!(fit((3840, 2160), (960, 540)), (960, 540));
        assert_eq!(fit((640, 360), (960, 540)), (640, 360));
        let (w, h) = fit((1921, 1081), (960, 540));
        assert!(w % 2 == 0 && h % 2 == 0);
    }

    #[test]
    fn only_h264_is_promised_and_every_refusal_explains_itself() {
        assert!(unsupported_reason(Some("h264"), false).is_none());
        assert!(
            unsupported_reason(Some("hevc"), false)
                .is_some_and(|m| m.contains("hevc") && m.contains("H.264"))
        );
        assert!(unsupported_reason(Some("h264"), true).is_some_and(|m| m.contains("uszkodzony")));
        assert!(unsupported_reason(None, false).is_some());
    }
}
