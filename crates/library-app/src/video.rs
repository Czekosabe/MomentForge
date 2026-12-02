//! Playback adapter of the library window (Phase 02-A): opens one clip at a time in the limited H.264 player of the playback PoC, WITHOUT audio
//! (no audible output in this phase). One player thread owns the D3D11 device and the decoder; it is created on first use, so the library
//! window costs nothing until a clip is opened. The UI thread sends commands and reads the newest converted frame from a single-slot mailbox;
//! nothing here blocks the UI thread. A clip that cannot be played yields an explicit message, never a panic or a hang.
//!
//! Gate before the backend: the pure-std container probe (`media_core`) refuses damaged files and anything that is not H.264 before Media
//! Foundation sees the file (L-41: Media Foundation leaks a handle on unrecognised files; HEVC is not promised).

use eframe::egui;
use media_core::probe::{ProbeLimits, probe_file};
use playback_poc::clock::HNS_PER_S;
use playback_poc::media::Gpu;
use playback_poc::player::{Event, VideoPlayer, new_clock};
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
    /// Start playing.
    Play,
    /// Pause.
    Pause,
    /// Seek to `t` (100 ns units); clamped to the clip. `tag` is echoed in the frame that results.
    Seek {
        /// Target.
        t: i64,
        /// Tag.
        tag: u64,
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

/// State visible to the UI.
#[derive(Debug, Default, Clone)]
pub struct Info {
    /// A clip is open.
    pub open: bool,
    /// Playing.
    pub playing: bool,
    /// Last error text.
    pub error: Option<String>,
    /// Duration (s).
    pub duration_s: f64,
    /// Position of the last frame (s).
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
}

/// Shared state.
#[derive(Debug, Default)]
pub struct Shared {
    slot: Mutex<Option<FrameOut>>,
    info: Mutex<Info>,
}

/// Why a clip cannot be played by the limited player, judged from the library's own metadata (no backend involved).
#[must_use]
pub fn unsupported_reason(video_codec: Option<&str>, damaged: bool) -> Option<String> {
    if damaged {
        return Some("Plik jest uszkodzony lub niekompletny — nie zostanie otwarty.".into());
    }
    match video_codec {
        Some("h264") => None,
        Some(c) => Some(format!(
            "Kodek wideo „{c}” nie jest obsługiwany przez ograniczony odtwarzacz tej fazy (tylko H.264, bez dźwięku). Klip jest zindeksowany, ale nie można go tu odtworzyć."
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
}

impl Video {
    /// Creates the handle; no thread and no GPU device yet.
    #[must_use]
    pub fn new(ctx: egui::Context) -> Self {
        Self {
            ctx,
            tx: None,
            shared: Arc::new(Shared::default()),
            thread: None,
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
            let (s2, ctx) = (Arc::clone(&self.shared), self.ctx.clone());
            match std::thread::Builder::new()
                .name("mf-lib-player".into())
                .spawn(move || run(&rx, &s2, &ctx))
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

    /// Shuts the thread down and releases the device (used by the memory inventory: "after playback").
    pub fn shutdown(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Cmd::Quit);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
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

struct Session {
    player: VideoPlayer,
    clock: playback_poc::player::SharedClock,
    tag: u64,
    pending_frame: bool,
    duration_hns: i64,
}

struct State {
    sess: Option<Session>,
    playing: bool,
    buf: Vec<u8>,
}

fn open_session(
    gpu: &Gpu,
    shared: &Shared,
    path: &str,
    max_out: (u32, u32),
    tag: u64,
) -> Result<Session, String> {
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
    let clock = new_clock(0);
    let player = VideoPlayer::open_scaled(path, gpu, true, false, clock.clone(), Some(out), true)?;
    let (g, s) = player.decoder_frames();
    let duration_hns =
        i64::try_from(meta.duration_ms.unwrap_or(0)).unwrap_or(0) * (HNS_PER_S / 1000);
    set_info(shared, |i| {
        *i = Info {
            open: true,
            duration_s: duration_hns as f64 / HNS_PER_S as f64,
            src_size: src,
            gpu_frames: g,
            sys_frames: s,
            open_ms: t0.elapsed().as_secs_f64() * 1e3,
            ..Info::default()
        };
    });
    let mut sess = Session {
        player,
        clock,
        tag,
        pending_frame: true,
        duration_hns,
    };
    sess.player.seek(0, true);
    Ok(sess)
}

/// Handles one command; `true` = quit.
fn handle(c: Cmd, gpu: &Gpu, shared: &Shared, ctx: &egui::Context, st: &mut State) -> bool {
    match c {
        Cmd::Quit => {
            drop(st.sess.take());
            gpu.flush();
            return true;
        }
        Cmd::Open { path, max_out, tag } => {
            drop(st.sess.take());
            gpu.flush();
            st.playing = false;
            set_info(shared, |i| *i = Info::default());
            match open_session(gpu, shared, &path, max_out, tag) {
                Ok(s) => st.sess = Some(s),
                Err(e) => set_info(shared, |i| i.error = Some(e)),
            }
            ctx.request_repaint();
        }
        Cmd::Play => {
            if let Some(s) = st.sess.as_mut() {
                if let Ok(mut cl) = s.clock.lock() {
                    cl.resume(Instant::now());
                }
                st.playing = true;
                set_info(shared, |i| i.playing = true);
            }
        }
        Cmd::Pause => {
            if let Some(s) = st.sess.as_mut()
                && let Ok(mut cl) = s.clock.lock()
            {
                cl.pause(Instant::now());
            }
            st.playing = false;
            set_info(shared, |i| i.playing = false);
        }
        Cmd::Seek { t, tag } => {
            if let Some(s) = st.sess.as_mut() {
                // only inside the verified range of the clip
                let t = t.clamp(0, (s.duration_hns - HNS_PER_S / 10).max(0));
                s.player.seek(t, false);
                s.tag = tag;
                s.pending_frame = true;
            }
        }
        Cmd::Close => {
            drop(st.sess.take());
            gpu.flush();
            st.playing = false;
            set_info(shared, |i| *i = Info::default());
            ctx.request_repaint();
        }
    }
    false
}

fn run(rx: &Receiver<Cmd>, shared: &Shared, ctx: &egui::Context) {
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
        let busy = st
            .sess
            .as_ref()
            .is_some_and(|s| st.playing || s.pending_frame);
        if !busy {
            // nothing to decode: block on the command channel (no spinning)
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(c) => {
                    if handle(c, &gpu, shared, ctx, &mut st) {
                        return;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
            continue;
        }
        let playing = st.playing;
        let Some(s) = st.sess.as_mut() else { continue };
        match s
            .player
            .step(Duration::from_millis(if playing { 4 } else { 15 }), playing)
        {
            Ok(Event::Presented { ts, .. }) => {
                let r0 = Instant::now();
                match s.player.read_back(&mut st.buf) {
                    Ok((w, h)) => {
                        let _ = r0;
                        let frame = FrameOut {
                            rgba: std::mem::take(&mut st.buf),
                            size: (w, h),
                            tag: s.tag,
                            ready: Instant::now(),
                        };
                        let mut overwritten = false;
                        if let Ok(mut slot) = shared.slot.lock() {
                            overwritten = slot.is_some();
                            if let Some(old) = slot.replace(frame) {
                                st.buf = old.rgba; // reuse the buffer of a frame the UI never took
                            }
                        }
                        s.pending_frame = false;
                        let (g, sys) = s.player.decoder_frames();
                        crate::sample_vram(&gpu);
                        set_info(shared, |i| {
                            i.pos_s = ts as f64 / HNS_PER_S as f64;
                            i.presented += 1;
                            i.gpu_frames = g;
                            i.sys_frames = sys;
                            if overwritten {
                                i.mailbox_overwritten += 1;
                            }
                        });
                        ctx.request_repaint();
                    }
                    Err(e) => set_info(shared, |i| i.error = Some(format!("odczyt klatki: {e}"))),
                }
            }
            Ok(Event::DroppedLate) => set_info(shared, |i| i.dropped_late += 1),
            Ok(Event::EndOfStream) => {
                if let Ok(mut c) = s.clock.lock() {
                    c.pause(Instant::now());
                }
                st.playing = false;
                set_info(shared, |i| i.playing = false);
                ctx.request_repaint();
            }
            Ok(_) => {}
            Err(e) => {
                set_info(shared, |i| i.error = Some(e));
                drop(st.sess.take());
                gpu.flush();
                st.playing = false;
                ctx.request_repaint();
            }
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
