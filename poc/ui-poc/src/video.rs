//! Video side of the UI performance proof of concept (Task 008, P01-H): one player thread owns the D3D11 device, the Media Foundation player
//! (`playback_poc`) and the silent audio mixer; the UI thread talks to it through a command channel and reads the LAST converted frame from a
//! single-slot mailbox. Nothing here blocks the UI thread: opening a file, seeking and decoding happen on the player thread; a missing or damaged
//! file produces an error message, never a panic or a hang of the UI.
//!
//! Path of a frame (measured, not claimed free): decoder texture (GPU) -> D3D11 video processor (GPU: NV12->RGBA, scaling to the preview size) ->
//! `Presenter::read_back` (GPU->CPU copy of the PREVIEW-sized target, a few MB) -> mailbox -> UI thread uploads it into an egui texture (CPU->GPU).
//! That is one GPU->CPU->GPU round trip of the preview-sized image per frame; the cost of each step is recorded.

use eframe::egui;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use playback_poc::clock::HNS_PER_S;
use playback_poc::container::{self, TrackKind};
use playback_poc::media::{Gpu, inspect};
use playback_poc::player::{AudioSet, Event, MixerCfg, VideoPlayer, new_clock};

/// Commands from the UI thread.
#[derive(Debug)]
pub enum Cmd {
    /// Open a file (the preview is scaled to fit `max_out`); `read_ids` reads the frame-number strip of the test media.
    Open {
        /// File path.
        path: String,
        /// Largest preview size.
        max_out: (u32, u32),
        /// Read the frame-number strip (bench only).
        read_ids: bool,
        /// Tag echoed in the first frame (measures open -> first frame).
        tag: u64,
    },
    /// Start playing.
    Play,
    /// Pause.
    Pause,
    /// Seek (`accurate`: decode to the exact frame); `tag` is echoed in the frame that results from it.
    Seek {
        /// Target (100 ns).
        t: i64,
        /// Accurate or keyframe seek.
        accurate: bool,
        /// Tag.
        tag: u64,
    },
    /// Close the clip (the thread keeps the device).
    Close,
    /// Track gain.
    Gain(usize, f32),
    /// Track mute.
    Mute(usize, bool),
    /// Terminate the thread.
    Quit,
}

/// A converted frame handed to the UI.
#[derive(Debug)]
pub struct FrameOut {
    /// RGBA pixels, `size.0 * size.1 * 4`.
    pub rgba: Vec<u8>,
    /// Size.
    pub size: (u32, u32),
    /// Tag of the command (Open/Seek) that caused it.
    pub tag: u64,
    /// Frame number read from the strip (bench media), if requested.
    pub id: Option<u32>,
    /// GPU->CPU readback time of this frame (ms).
    pub readback_ms: f64,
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
    /// Last error text (open failure etc.).
    pub error: Option<String>,
    /// Duration (s).
    pub duration_s: f64,
    /// Position of the last frame (s).
    pub pos_s: f64,
    /// Source size.
    pub src_size: (u32, u32),
    /// Preview size.
    pub out_size: (u32, u32),
    /// Audio track descriptions (identity from the container, not from the backend order).
    pub tracks: Vec<String>,
    /// Decoder evidence: frames as GPU textures / system memory.
    pub gpu_frames: u64,
    /// Frames that arrived in system memory (software path).
    pub sys_frames: u64,
    /// Frames presented / dropped late.
    pub presented: u64,
    /// Dropped late.
    pub dropped_late: u64,
    /// Frames replaced in the mailbox before the UI took them.
    pub mailbox_overwritten: u64,
    /// Open time (ms) of the last open on the player thread.
    pub open_ms: f64,
    /// Decoder name / adapter.
    pub adapter: String,
}

/// Shared state between the UI thread and the player thread.
#[derive(Debug, Default)]
pub struct Shared {
    /// The newest frame (single slot).
    pub slot: Mutex<Option<FrameOut>>,
    /// Info for the UI.
    pub info: Mutex<Info>,
}

/// Handle owned by the UI.
#[derive(Debug)]
pub struct Video {
    tx: Sender<Cmd>,
    /// Shared state.
    pub shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Video {
    /// Starts the player thread on the adapter with `luid` (text as printed by `mf-play inventory`; `None` = default).
    pub fn start(ctx: egui::Context, luid: Option<String>) -> Result<Self, String> {
        let (tx, rx) = channel::<Cmd>();
        let shared = Arc::new(Shared::default());
        let s2 = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("mf-ui-player".into())
            .spawn(move || run(&rx, &s2, &ctx, luid.as_deref()))
            .map_err(|e| format!("thread: {e}"))?;
        Ok(Self {
            tx,
            shared,
            thread: Some(thread),
        })
    }

    /// Sends a command (never blocks).
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    /// Takes the newest frame, if any.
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
}

impl Drop for Video {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn fit(src: (u32, u32), max: (u32, u32)) -> (u32, u32) {
    let s = (f64::from(max.0) / f64::from(src.0.max(1)))
        .min(f64::from(max.1) / f64::from(src.1.max(1)))
        .min(1.0);
    let even = |v: f64| (((v * s) as u32).max(2)) & !1;
    (even(f64::from(src.0)), even(f64::from(src.1)))
}

struct Session {
    player: VideoPlayer,
    audio: Option<AudioSet>,
    clock: playback_poc::player::SharedClock,
    tag: u64,
    pending_frame: bool,
}

fn set_info(shared: &Shared, f: impl FnOnce(&mut Info)) {
    if let Ok(mut i) = shared.info.lock() {
        f(&mut i);
    }
}

fn open_session(
    gpu: &Gpu,
    shared: &Shared,
    path: &str,
    max_out: (u32, u32),
    read_ids: bool,
    tag: u64,
) -> Result<Session, String> {
    let t0 = Instant::now();
    let meta = inspect(path)?; // refuses damaged containers before the backend (container::quick_check inside)
    let clock = new_clock(0);
    let probe = playback_poc::media::VideoSource::open(path, None)
        .map(|v| v.size)
        .unwrap_or((1920, 1080));
    let out = fit(probe, max_out);
    let player =
        VideoPlayer::open_scaled(path, gpu, true, read_ids, clock.clone(), Some(out), true)?;
    // audio tracks: identity from the container, mapping verified against the backend order
    let mut tracks = Vec::new();
    let mut audio = None;
    if let Ok(info) = container::read_container(Path::new(path)) {
        let backend: Vec<(u32, u32)> = meta
            .streams
            .iter()
            .filter(|s| s.kind == playback_poc::media::Kind::Audio)
            .map(|s| s.audio)
            .collect();
        let binding = container::bind_audio(&info, &backend);
        let audio_tracks: Vec<_> = info
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .collect();
        for (k, t) in audio_tracks.iter().enumerate() {
            tracks.push(format!(
                "#{k} id {} {} {} ch {}",
                t.id,
                t.language.clone().unwrap_or_else(|| "und".into()),
                t.name.clone().unwrap_or_default(),
                t.channels.unwrap_or(0)
            ));
        }
        if !audio_tracks.is_empty()
            && !matches!(binding.basis, container::BindingBasis::Unverified(_))
        {
            let reverse =
                backend.len() > 1 && binding.backend_ordinal.first() == Some(&(backend.len() - 1));
            if let Ok(mut a) =
                AudioSet::open(path, audio_tracks.len().min(8), 0, clock.clone(), reverse)
                && a.start_mixer(MixerCfg {
                    realtime: true,
                    ..MixerCfg::default()
                })
                .is_ok()
            {
                audio = Some(a);
            }
        }
    }
    let (g, s) = player.decoder_frames();
    set_info(shared, |i| {
        i.open = true;
        i.playing = false;
        i.error = None;
        i.duration_s = meta.duration as f64 / HNS_PER_S as f64;
        i.pos_s = 0.0;
        i.src_size = probe;
        i.out_size = out;
        i.tracks = tracks;
        i.gpu_frames = g;
        i.sys_frames = s;
        i.open_ms = t0.elapsed().as_secs_f64() * 1e3;
        i.adapter = gpu.adapter.clone();
    });
    let mut sess = Session {
        player,
        audio,
        clock,
        tag,
        pending_frame: true,
    };
    sess.player.seek(0, true);
    Ok(sess)
}

fn run(rx: &Receiver<Cmd>, shared: &Shared, ctx: &egui::Context, luid: Option<&str>) {
    let gpu = match Gpu::new(luid) {
        Ok(g) => g,
        Err(e) => {
            set_info(shared, |i| i.error = Some(format!("GPU: {e}")));
            return;
        }
    };
    let mut sess: Option<Session> = None;
    let mut playing = false;
    let mut buf: Vec<u8> = Vec::new();
    loop {
        // commands first
        loop {
            let cmd = match rx.try_recv() {
                Ok(c) => c,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
            };
            match cmd {
                Cmd::Quit => {
                    drop(sess.take());
                    gpu.flush();
                    return;
                }
                Cmd::Open {
                    path,
                    max_out,
                    read_ids,
                    tag,
                } => {
                    drop(sess.take());
                    gpu.flush();
                    playing = false;
                    set_info(shared, |i| *i = Info::default());
                    match open_session(&gpu, shared, &path, max_out, read_ids, tag) {
                        Ok(s) => sess = Some(s),
                        Err(e) => set_info(shared, |i| i.error = Some(e)),
                    }
                    ctx.request_repaint();
                }
                Cmd::Play => {
                    if let Some(s) = sess.as_mut() {
                        if let Ok(mut c) = s.clock.lock() {
                            c.resume(Instant::now());
                        }
                        playing = true;
                        set_info(shared, |i| i.playing = true);
                    }
                }
                Cmd::Pause => {
                    if let Some(s) = sess.as_mut()
                        && let Ok(mut c) = s.clock.lock()
                    {
                        c.pause(Instant::now());
                    }
                    playing = false;
                    set_info(shared, |i| i.playing = false);
                }
                Cmd::Seek { t, accurate, tag } => {
                    if let Some(s) = sess.as_mut() {
                        s.player.seek(t, accurate);
                        if let Some(a) = s.audio.as_ref() {
                            a.seek(t);
                        }
                        s.tag = tag;
                        s.pending_frame = true;
                    }
                }
                Cmd::Close => {
                    drop(sess.take());
                    gpu.flush();
                    playing = false;
                    set_info(shared, |i| *i = Info::default());
                    ctx.request_repaint();
                }
                Cmd::Gain(k, g) => {
                    if let Some(a) = sess.as_ref().and_then(|s| s.audio.as_ref())
                        && let Some(t) = a.tracks.get(k)
                    {
                        t.set_gain(g);
                    }
                }
                Cmd::Mute(k, m) => {
                    if let Some(a) = sess.as_ref().and_then(|s| s.audio.as_ref())
                        && let Some(t) = a.tracks.get(k)
                    {
                        t.set_muted(m);
                    }
                }
            }
        }
        let Some(s) = sess.as_mut() else {
            // nothing open: sleep until a command arrives (no polling)
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(c) => {
                    // push back by handling in the next iteration: re-send through a local queue is not possible, so handle inline
                    if handle_inline(c, &gpu, shared, ctx, &mut sess, &mut playing) {
                        return;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
            continue;
        };
        if !playing && !s.pending_frame {
            // paused and no frame owed: block on the command channel (no spinning, no CPU)
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(c) => {
                    if handle_inline(c, &gpu, shared, ctx, &mut sess, &mut playing) {
                        return;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
            continue;
        }
        match s
            .player
            .step(Duration::from_millis(if playing { 4 } else { 15 }), playing)
        {
            Ok(Event::Presented { ts, id, .. }) => {
                let r0 = Instant::now();
                match s.player.read_back(&mut buf) {
                    Ok((w, h)) => {
                        let readback_ms = r0.elapsed().as_secs_f64() * 1e3;
                        let frame = FrameOut {
                            rgba: std::mem::take(&mut buf),
                            size: (w, h),
                            tag: s.tag,
                            id,
                            readback_ms,
                            ready: Instant::now(),
                        };
                        let mut overwritten = false;
                        if let Ok(mut slot) = shared.slot.lock() {
                            overwritten = slot.is_some();
                            if let Some(old) = slot.replace(frame) {
                                buf = old.rgba; // reuse the buffer of the frame the UI never took
                            }
                        }
                        s.pending_frame = false;
                        let (g, sys) = s.player.decoder_frames();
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
                    Err(e) => set_info(shared, |i| i.error = Some(format!("readback: {e}"))),
                }
            }
            Ok(Event::DroppedLate) => set_info(shared, |i| i.dropped_late += 1),
            Ok(Event::EndOfStream) => {
                if let Ok(mut c) = s.clock.lock() {
                    c.pause(Instant::now());
                }
                playing = false;
                set_info(shared, |i| i.playing = false);
                ctx.request_repaint();
            }
            Ok(_) => {}
            Err(e) => {
                set_info(shared, |i| i.error = Some(e));
                drop(sess.take());
                gpu.flush();
                playing = false;
                ctx.request_repaint();
            }
        }
    }
}

/// Handles a command received while the loop was blocked; `true` = quit.
fn handle_inline(
    c: Cmd,
    gpu: &Gpu,
    shared: &Shared,
    ctx: &egui::Context,
    sess: &mut Option<Session>,
    playing: &mut bool,
) -> bool {
    match c {
        Cmd::Quit => {
            drop(sess.take());
            gpu.flush();
            return true;
        }
        Cmd::Open {
            path,
            max_out,
            read_ids,
            tag,
        } => {
            drop(sess.take());
            gpu.flush();
            *playing = false;
            set_info(shared, |i| *i = Info::default());
            match open_session(gpu, shared, &path, max_out, read_ids, tag) {
                Ok(s) => *sess = Some(s),
                Err(e) => set_info(shared, |i| i.error = Some(e)),
            }
            ctx.request_repaint();
        }
        Cmd::Play => {
            if let Some(s) = sess.as_mut() {
                if let Ok(mut cl) = s.clock.lock() {
                    cl.resume(Instant::now());
                }
                *playing = true;
                set_info(shared, |i| i.playing = true);
            }
        }
        Cmd::Pause => {
            if let Some(s) = sess.as_mut()
                && let Ok(mut cl) = s.clock.lock()
            {
                cl.pause(Instant::now());
            }
            *playing = false;
            set_info(shared, |i| i.playing = false);
        }
        Cmd::Seek { t, accurate, tag } => {
            if let Some(s) = sess.as_mut() {
                s.player.seek(t, accurate);
                if let Some(a) = s.audio.as_ref() {
                    a.seek(t);
                }
                s.tag = tag;
                s.pending_frame = true;
            }
        }
        Cmd::Close => {
            drop(sess.take());
            gpu.flush();
            *playing = false;
            set_info(shared, |i| *i = Info::default());
            ctx.request_repaint();
        }
        Cmd::Gain(k, g) => {
            if let Some(t) = sess
                .as_ref()
                .and_then(|s| s.audio.as_ref())
                .and_then(|a| a.tracks.get(k))
            {
                t.set_gain(g);
            }
        }
        Cmd::Mute(k, m) => {
            if let Some(t) = sess
                .as_ref()
                .and_then(|s| s.audio.as_ref())
                .and_then(|a| a.tracks.get(k))
            {
                t.set_muted(m);
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn preview_fit_keeps_aspect_and_even_sizes() {
        assert_eq!(fit((1920, 1080), (960, 540)), (960, 540));
        assert_eq!(fit((3840, 2160), (960, 540)), (960, 540));
        assert_eq!(fit((1080, 1920), (960, 540)), (302, 540)); // 303.75 rounded down to even
        assert_eq!(fit((640, 360), (960, 540)), (640, 360)); // never upscaled
        let (w, h) = fit((1921, 1081), (960, 540));
        assert!(w % 2 == 0 && h % 2 == 0);
    }
}
