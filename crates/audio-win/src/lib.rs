//! WASAPI **shared-mode** render output for the MomentForge player.
//!
//! What this module does NOT do (by design, owner's rules): no exclusive mode, no loopback or microphone capture, no change of the Windows default
//! device, of the endpoint volume or of any other application's session, no dependency on SteelSeries Sonar.
//!
//! Design:
//! * All COM objects live on ONE dedicated worker thread (COM initialised there, multithreaded apartment). Callers talk to it through a channel and
//!   wait at most `CALL_TIMEOUT` for every answer. A driver call that never returns therefore blocks only the worker: the caller gets an error, the
//!   engine switches to its silent fallback, and the worker is detached and counted (`detached_workers`). A timeout is NOT proof that the native
//!   call stopped.
//! * The stream format is fixed: 48 kHz, 2 channels, 32-bit float, with `AUTOCONVERTPCM` + default-quality SRC so that the audio engine adapts it to
//!   whatever the endpoint's mix format is.
//! * Position bookkeeping stays in the engine (frames written minus `GetCurrentPadding`); `device_clock` reads `IAudioClock` for diagnostics so
//!   the two can be compared (PLY-07).
//! * Dropping the output stops the stream, releases the interfaces and ends the worker, i.e. releases the endpoint.
//!
//! All `unsafe` of the audio path is in this file; every block has a `SAFETY` comment and is listed in `docs/UNSAFE_INVENTORY.md`.

#![cfg(windows)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use player::AudioOutput;
use player::model::{CH, RATE};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, DEVICE_STATE_ACTIVE, IAudioClient, IAudioClock,
    IAudioRenderClient, IAudioStreamVolume, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume,
    MMDeviceEnumerator, WAVEFORMATEX, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};

/// Longest wait for one answer of the worker.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(2);
/// Requested shared-mode buffer (100 ns units): 200 ms.
const BUFFER_HNS: i64 = 2_000_000;
/// `WAVE_FORMAT_IEEE_FLOAT`.
const FORMAT_IEEE_FLOAT: u16 = 3;

static DETACHED: AtomicUsize = AtomicUsize::new(0);

/// Number of worker threads that did not finish when their output was dropped (blocked driver calls).
#[must_use]
pub fn detached_workers() -> usize {
    DETACHED.load(Ordering::SeqCst)
}

/// An active render endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// Endpoint id string (stable across runs; do not log it publicly).
    pub id: String,
    /// Friendly name.
    pub name: String,
    /// It is the default multimedia render endpoint at the time of listing.
    pub is_default: bool,
}

/// Facts about an opened stream.
#[derive(Debug, Clone)]
pub struct OpenInfo {
    /// Friendly name of the endpoint.
    pub name: String,
    /// Buffer size in frames reported by WASAPI.
    pub buffer_frames: usize,
    /// Mix format of the endpoint (Hz, channels), informational.
    pub mix_rate: u32,
    /// Mix channels.
    pub mix_channels: u16,
    /// `IAudioClock` frequency (units per second).
    pub clock_frequency: u64,
}

fn err<E: std::fmt::Debug>(what: &str) -> impl FnOnce(E) -> String + '_ {
    move |e| format!("{what}: {e:?}")
}

fn friendly_name(dev: &IMMDevice) -> String {
    // SAFETY: `dev` is a valid COM interface owned by the caller; OpenPropertyStore only reads.
    let Ok(store) = (unsafe { dev.OpenPropertyStore(STGM_READ) }) else {
        return String::from("(brak nazwy)");
    };
    // SAFETY: `store` is valid; the key constant lives for the whole program; the returned PROPVARIANT owns its data and clears itself on drop.
    match unsafe { store.GetValue(&PKEY_Device_FriendlyName) } {
        Ok(v) => v.to_string(),
        Err(_) => String::from("(brak nazwy)"),
    }
}

fn device_id(dev: &IMMDevice) -> String {
    // SAFETY: GetId returns a CoTaskMem-allocated, NUL-terminated wide string that we free exactly once below.
    let Ok(p) = (unsafe { dev.GetId() }) else {
        return String::new();
    };
    // SAFETY: `p` is a valid NUL-terminated wide string until it is freed on the next line.
    let s = unsafe { p.to_string() }.unwrap_or_default();
    // SAFETY: `p` was allocated by the COM task allocator by GetId and is not used afterwards.
    unsafe { CoTaskMemFree(Some(p.0 as *const core::ffi::c_void)) };
    s
}

fn enumerator() -> Result<IMMDeviceEnumerator, String> {
    // SAFETY: standard activation of the system device enumerator; COM is initialised on the calling thread by the callers of this function.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .map_err(err("MMDeviceEnumerator"))
}

fn list_here() -> Result<Vec<Endpoint>, String> {
    let en = enumerator()?;
    let default_id = {
        // SAFETY: `en` is valid; a missing default endpoint is reported as an error and treated as "no default".
        unsafe { en.GetDefaultAudioEndpoint(eRender, eMultimedia) }
            .map(|d| device_id(&d))
            .unwrap_or_default()
    };
    // SAFETY: `en` is valid.
    let coll = unsafe { en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }
        .map_err(err("EnumAudioEndpoints"))?;
    // SAFETY: `coll` is valid.
    let n = unsafe { coll.GetCount() }.map_err(err("GetCount"))?;
    let mut v = Vec::new();
    for i in 0..n {
        // SAFETY: `i < n`, `coll` is valid.
        if let Ok(d) = unsafe { coll.Item(i) } {
            let id = device_id(&d);
            v.push(Endpoint {
                is_default: !id.is_empty() && id == default_id,
                name: friendly_name(&d),
                id,
            });
        }
    }
    Ok(v)
}

/// Runs `f` on a short-lived thread with COM initialised, waiting at most `CALL_TIMEOUT`.
fn on_com_thread<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("mf-audio-enum".into())
        .spawn(move || {
            // SAFETY: first COM call of this thread; balanced by CoUninitialize below when it succeeded.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let r = if hr.is_ok() {
                let r = f();
                // SAFETY: balances the successful CoInitializeEx above; all COM objects created by `f` were dropped when it returned.
                unsafe { CoUninitialize() };
                r
            } else {
                Err(format!("CoInitializeEx: {hr:?}"))
            };
            let _ = tx.send(r);
        })
        .map_err(err("thread"))?;
    rx.recv_timeout(CALL_TIMEOUT)
        .map_err(|_| "enumeration timed out".to_string())?
}

/// Lists the active render endpoints (read-only).
pub fn list_endpoints() -> Result<Vec<Endpoint>, String> {
    on_com_thread(list_here)
}

struct Dev {
    client: IAudioClient,
    render: IAudioRenderClient,
    clock: Option<IAudioClock>,
    frequency: u64,
    buffer_frames: u32,
}

fn open_dev(id: Option<&str>) -> Result<(Dev, OpenInfo), String> {
    let en = enumerator()?;
    let device = match id {
        // SAFETY: `en` is valid.
        None => unsafe { en.GetDefaultAudioEndpoint(eRender, eMultimedia) }
            .map_err(err("no default render endpoint"))?,
        Some(want) => {
            // SAFETY: `en` is valid.
            let coll = unsafe { en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }
                .map_err(err("EnumAudioEndpoints"))?;
            // SAFETY: `coll` is valid.
            let n = unsafe { coll.GetCount() }.map_err(err("GetCount"))?;
            let mut found = None;
            for i in 0..n {
                // SAFETY: `i < n`.
                if let Ok(d) = unsafe { coll.Item(i) }
                    && device_id(&d) == want
                {
                    found = Some(d);
                    break;
                }
            }
            found.ok_or_else(|| "endpoint not found among active render endpoints".to_string())?
        }
    };
    let name = friendly_name(&device);
    // SAFETY: `device` is valid; activation with no parameters is the documented way to get IAudioClient.
    let client: IAudioClient =
        unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(err("Activate(IAudioClient)"))?;

    // Informational: the endpoint's own mix format.
    let (mix_rate, mix_channels) = {
        // SAFETY: `client` is valid; the returned block is CoTaskMem-allocated and freed below.
        match unsafe { client.GetMixFormat() } {
            Ok(p) if !p.is_null() => {
                // SAFETY: `p` points to a valid WAVEFORMATEX (packed): fields are read unaligned by value, never by reference.
                let r = unsafe {
                    (
                        std::ptr::read_unaligned(std::ptr::addr_of!((*p).nSamplesPerSec)),
                        std::ptr::read_unaligned(std::ptr::addr_of!((*p).nChannels)),
                    )
                };
                // SAFETY: allocated by GetMixFormat with the task allocator; not used afterwards.
                unsafe { CoTaskMemFree(Some(p as *const core::ffi::c_void)) };
                r
            }
            _ => (0, 0),
        }
    };

    let bytes_per_frame = (CH * 4) as u16;
    let fmt = WAVEFORMATEX {
        wFormatTag: FORMAT_IEEE_FLOAT,
        nChannels: CH as u16,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * u32::from(bytes_per_frame),
        nBlockAlign: bytes_per_frame,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    // SAFETY: `fmt` is a fully initialised WAVEFORMATEX that outlives the call; shared mode with automatic format conversion never takes the endpoint
    // exclusively and does not change any system setting.
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            BUFFER_HNS,
            0,
            &fmt,
            None,
        )
    }
    .map_err(err("IAudioClient::Initialize"))?;
    // SAFETY: the client is initialised.
    let buffer_frames = unsafe { client.GetBufferSize() }.map_err(err("GetBufferSize"))?;
    // SAFETY: the client is initialised; the service interface is a reference counted COM object.
    let render: IAudioRenderClient =
        unsafe { client.GetService() }.map_err(err("GetService(IAudioRenderClient)"))?;
    // SAFETY: as above.
    let clock: Option<IAudioClock> = unsafe { client.GetService() }.ok();
    // SAFETY: `clock` is valid when present.
    let frequency = clock
        .as_ref()
        .and_then(|c| unsafe { c.GetFrequency() }.ok())
        .unwrap_or(0);
    let info = OpenInfo {
        name,
        buffer_frames: buffer_frames as usize,
        mix_rate,
        mix_channels,
        clock_frequency: frequency,
    };
    Ok((
        Dev {
            client,
            render,
            clock,
            frequency,
            buffer_frames,
        },
        info,
    ))
}

impl Dev {
    fn padding(&self) -> Result<u32, String> {
        // SAFETY: the client is initialised and owned by this thread.
        unsafe { self.client.GetCurrentPadding() }.map_err(err("GetCurrentPadding"))
    }

    fn write(&self, samples: &[f32]) -> Result<(), String> {
        let frames = samples.len() / CH;
        if frames == 0 {
            return Ok(());
        }
        let free = self.buffer_frames.saturating_sub(self.padding()?) as usize;
        if frames > free {
            return Err(format!("write of {frames} frames exceeds the free {free}"));
        }
        let n = u32::try_from(frames).map_err(err("frames"))?;
        // SAFETY: the render client is initialised; `n <= free`, so WASAPI hands out room for `n` frames.
        let dst = unsafe { self.render.GetBuffer(n) }.map_err(err("GetBuffer"))?;
        if dst.is_null() {
            return Err("GetBuffer returned null".into());
        }
        // SAFETY: `dst` addresses room for `n` frames of CH 32-bit floats (the stream format), `samples` holds `frames * CH` floats, and the two
        // regions cannot overlap (one is WASAPI's buffer, the other a Rust slice). Byte copy: `dst` need not be 4-byte aligned for this call.
        unsafe {
            std::ptr::copy_nonoverlapping(
                samples.as_ptr().cast::<u8>(),
                dst,
                frames * CH * std::mem::size_of::<f32>(),
            );
        }
        // SAFETY: matches the preceding GetBuffer(n) with the same frame count.
        unsafe { self.render.ReleaseBuffer(n, 0) }.map_err(err("ReleaseBuffer"))
    }

    fn start(&self) -> Result<(), String> {
        // SAFETY: the client is initialised and used only from the worker thread that owns this `Dev`.
        unsafe { self.client.Start() }.map_err(err("Start"))
    }

    fn stop(&self) -> Result<(), String> {
        // SAFETY: as in `start`.
        unsafe { self.client.Stop() }.map_err(err("Stop"))
    }

    /// Stop + discard every buffered frame (`IAudioClient::Reset` is only valid while stopped).
    fn reset(&self) -> Result<(), String> {
        self.stop()?;
        // SAFETY: as in `start`; the stream is stopped, which is the precondition of Reset.
        unsafe { self.client.Reset() }.map_err(err("Reset"))
    }

    /// Reads (never sets) the session and stream volume of this stream.
    fn volumes(&self) -> Result<StreamVolume, String> {
        // SAFETY: the client is initialised; GetService returns new references or an error.
        let session: ISimpleAudioVolume =
            unsafe { self.client.GetService() }.map_err(err("GetService(ISimpleAudioVolume)"))?;
        // SAFETY: valid interface.
        let session_master =
            unsafe { session.GetMasterVolume() }.map_err(err("GetMasterVolume"))?;
        // SAFETY: valid interface.
        let session_muted = unsafe { session.GetMute() }
            .map_err(err("GetMute"))?
            .as_bool();
        // SAFETY: as above.
        let stream: IAudioStreamVolume =
            unsafe { self.client.GetService() }.map_err(err("GetService(IAudioStreamVolume)"))?;
        // SAFETY: valid interface.
        let n = unsafe { stream.GetChannelCount() }.map_err(err("GetChannelCount"))?;
        let mut stream_channels = vec![0f32; n.min(64) as usize];
        // SAFETY: the slice has exactly as many elements as the channel count passed (bounded to 64; a stream has at most a handful).
        unsafe { stream.GetAllVolumes(&mut stream_channels) }.map_err(err("GetAllVolumes"))?;
        Ok(StreamVolume {
            session_master,
            session_muted,
            stream_channels,
        })
    }

    fn clock_frames(&self) -> Result<(u64, u64), String> {
        let c = self.clock.as_ref().ok_or("no IAudioClock")?;
        let (mut pos, mut qpc) = (0u64, 0u64);
        // SAFETY: both pointers refer to live locals for the duration of the call.
        unsafe { c.GetPosition(&mut pos, Some(&mut qpc)) }
            .map_err(err("IAudioClock::GetPosition"))?;
        if self.frequency == 0 {
            return Err("IAudioClock frequency is 0".into());
        }
        let frames = (u128::from(pos) * u128::from(RATE) / u128::from(self.frequency)) as u64;
        Ok((frames, qpc))
    }
}

#[derive(Debug)]
enum Cmd {
    Buffered,
    Write(Vec<f32>),
    Start,
    Stop,
    Reset,
    Clock,
    Volume,
    Quit,
}

#[derive(Debug)]
enum Reply {
    Unit,
    Frames(usize),
    Clock(u64, u64),
    Volume(StreamVolume),
}

/// The volume settings of this output's OWN stream and session, as read (Task 030, L-232 diagnosis: never set).
#[derive(Debug, Clone, PartialEq)]
pub struct StreamVolume {
    /// `ISimpleAudioVolume` of the session (0..=1) and its mute state.
    pub session_master: f32,
    pub session_muted: bool,
    /// `IAudioStreamVolume` of the stream: one factor per channel (0..=1).
    pub stream_channels: Vec<f32>,
}

struct Req {
    cmd: Cmd,
    reply: Sender<Result<Reply, String>>,
}

fn worker(id: Option<String>, rx: Receiver<Req>, init: Sender<Result<OpenInfo, String>>) {
    // SAFETY: first COM call on this thread; balanced by CoUninitialize at the end of this function after every COM object was dropped.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if hr.is_err() {
        let _ = init.send(Err(format!("CoInitializeEx: {hr:?}")));
        return;
    }
    {
        let (dev, info) = match open_dev(id.as_deref()) {
            Ok(x) => x,
            Err(e) => {
                let _ = init.send(Err(e));
                // SAFETY: balances the successful CoInitializeEx; the failed `open_dev` already dropped its objects.
                unsafe { CoUninitialize() };
                return;
            }
        };
        let _ = init.send(Ok(info));
        while let Ok(req) = rx.recv() {
            let r = match req.cmd {
                Cmd::Buffered => dev.padding().map(|p| Reply::Frames(p as usize)),
                Cmd::Write(s) => dev.write(&s).map(|()| Reply::Unit),
                Cmd::Start => dev.start().map(|()| Reply::Unit),
                Cmd::Stop => dev.stop().map(|()| Reply::Unit),
                Cmd::Reset => dev.reset().map(|()| Reply::Unit),
                Cmd::Clock => dev.clock_frames().map(|(f, q)| Reply::Clock(f, q)),
                Cmd::Volume => dev.volumes().map(Reply::Volume),
                Cmd::Quit => {
                    let _ = req.reply.send(Ok(Reply::Unit));
                    break;
                }
            };
            let _ = req.reply.send(r);
        }
        // Stop the stream before the interfaces are released (a failure is irrelevant at this point).
        let _ = dev.stop();
    }
    // SAFETY: balances the successful CoInitializeEx; `dev` and every other COM object were dropped in the block above.
    unsafe { CoUninitialize() };
}

/// A WASAPI shared-mode output; implements `player::AudioOutput`.
#[derive(Debug)]
pub struct WasapiOutput {
    tx: Sender<Req>,
    rx: Receiver<Result<Reply, String>>,
    reply_tx: Sender<Result<Reply, String>>,
    thread: Option<JoinHandle<()>>,
    info: OpenInfo,
    broken: bool,
}

impl WasapiOutput {
    /// Opens `endpoint_id` (as listed by `list_endpoints`) or the default multimedia render endpoint. The stream is created stopped and empty.
    pub fn open(endpoint_id: Option<&str>) -> Result<Self, String> {
        let (tx, wrx) = mpsc::channel::<Req>();
        let (init_tx, init_rx) = mpsc::channel();
        let (reply_tx, rx) = mpsc::channel();
        let id = endpoint_id.map(str::to_owned);
        let thread = std::thread::Builder::new()
            .name("mf-wasapi".into())
            .spawn(move || worker(id, wrx, init_tx))
            .map_err(err("thread"))?;
        match init_rx.recv_timeout(CALL_TIMEOUT) {
            Ok(Ok(info)) => Ok(Self {
                tx,
                rx,
                reply_tx,
                thread: Some(thread),
                info,
                broken: false,
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                DETACHED.fetch_add(1, Ordering::SeqCst);
                Err("opening the audio endpoint timed out".into())
            }
        }
    }

    /// Facts about the opened stream.
    #[must_use]
    pub fn info(&self) -> &OpenInfo {
        &self.info
    }

    fn call(&mut self, cmd: Cmd) -> Result<Reply, String> {
        if self.broken {
            return Err("the audio device is no longer responding".into());
        }
        self.tx
            .send(Req {
                cmd,
                reply: self.reply_tx.clone(),
            })
            .map_err(|_| {
                self.broken = true;
                "the audio worker ended".to_string()
            })?;
        match self.rx.recv_timeout(CALL_TIMEOUT) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => {
                self.broken = true;
                Err("audio device call timed out".into())
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.broken = true;
                Err("the audio worker ended".into())
            }
        }
    }

    /// The session and stream volume of this output, READ ONLY (Task 030 diagnosis of L-232; nothing is ever set).
    pub fn stream_volume(&mut self) -> Result<StreamVolume, String> {
        match self.call(Cmd::Volume)? {
            Reply::Volume(v) => Ok(v),
            other => Err(format!("unexpected reply {other:?}")),
        }
    }

    /// `IAudioClock` position as `(frames at 48 kHz, QPC time in 100 ns)`, for diagnostics.
    pub fn device_clock(&mut self) -> Result<(u64, u64), String> {
        match self.call(Cmd::Clock)? {
            Reply::Clock(f, q) => Ok((f, q)),
            other => Err(format!("unexpected reply {other:?}")),
        }
    }
}

impl AudioOutput for WasapiOutput {
    fn name(&self) -> String {
        self.info.name.clone()
    }
    fn buffer_frames(&self) -> usize {
        self.info.buffer_frames
    }
    fn buffered_frames(&mut self) -> Result<usize, String> {
        match self.call(Cmd::Buffered)? {
            Reply::Frames(n) => Ok(n),
            other => Err(format!("unexpected reply {other:?}")),
        }
    }
    fn write(&mut self, interleaved: &[f32]) -> Result<(), String> {
        self.call(Cmd::Write(interleaved.to_vec())).map(|_| ())
    }
    fn start(&mut self) -> Result<(), String> {
        self.call(Cmd::Start).map(|_| ())
    }
    fn stop(&mut self) -> Result<(), String> {
        self.call(Cmd::Stop).map(|_| ())
    }
    fn reset(&mut self) -> Result<(), String> {
        self.call(Cmd::Reset).map(|_| ())
    }
}

impl Drop for WasapiOutput {
    fn drop(&mut self) {
        if !self.broken {
            let _ = self.call(Cmd::Quit);
        } else {
            // Dropping `tx` below also ends a worker that is merely slow; a worker blocked inside the driver cannot be cancelled.
        }
        let Some(h) = self.thread.take() else { return };
        let t0 = Instant::now();
        while !h.is_finished() && t0.elapsed() < CALL_TIMEOUT {
            std::thread::sleep(Duration::from_millis(2));
        }
        if h.is_finished() {
            let _ = h.join();
        } else {
            DETACHED.fetch_add(1, Ordering::SeqCst);
        }
    }
}
