//! WASAPI process loopback of ONE verified process tree (Task 029, ADR 0061), as a [`recording_core::audio::AudioFeed`].
//!
//! * Activation: `ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, IAudioClient, VT_BLOB(AUDIOCLIENT_ACTIVATION_PARAMS))` with
//!   `AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK` and `PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE` - the only mode this crate can request
//!   (no EXCLUDE, no device loopback, no microphone, no fallback). The completion handler is an agile COM object (`#[implement]` adds the free-threaded
//!   marshaler); it only signals a channel. When the completion never comes, the handler and the operation are deliberately leaked (never freed before
//!   the callback, as the API requires; counted in [`detached`]) and the source is refused.
//! * Format: the audio engine is asked for 48 kHz, 2 channels, 16-bit PCM (`AUTOCONVERTPCM | SRC_DEFAULT_QUALITY`), the working format of
//!   `recording_core::audio`; nothing is converted here.
//! * Capture: one thread per source in the COM multithreaded apartment, event driven (`EVENTCALLBACK`), waking at least every 50 ms. Every packet is
//!   copied out (`GetBuffer` .. `ReleaseBuffer` on the same thread, the full packet released at once); a packet flagged `SILENT` is never read; the device
//!   and QPC positions (QPC position in 100 ns units) are kept, the latter converted to [`Instant`]. Packets go to a bounded queue (oldest dropped and
//!   counted when the recorder does not take them).
//! * Identity: [`crate::identity::check`] before the activation, after it and before the first samples; then a watcher thread repeats it every 250 ms. A
//!   failure stops the capture and reports the source as lost.
#![allow(unsafe_code)] // COM/WASAPI calls; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md)

use crate::identity::{self, Allowlist, AudioTarget, HashCache};
use proc_job::ProcessIdentity;
use recording_core::RecError;
use recording_core::audio::{
    AudioEvent, AudioFeed, AudioFeedStats, AudioPacket, BYTES_PER_FRAME, CHANNELS, RATE,
};
use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioCaptureClient, IAudioClient, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVE_FORMAT_PCM, WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{BLOB, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows_core::{HRESULT, IUnknown, Interface, implement};

/// Longest wait for the asynchronous activation.
pub const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the identity of a source is checked while it is captured. A packet is handed to the recorder only after a check that STARTED after the
/// packet was read has passed (independent review, Task 029: otherwise up to one period of sound read between the last good check and a failing one -
/// e.g. of a foreign child that joined the tree - would reach the file); the hold of the recorder (`recording_core::audio::HOLD`) covers this delay.
pub const WATCH_PERIOD: Duration = Duration::from_millis(100);
/// Default bound of the queue between the capture thread and the recorder (packets; about 10 ms each, so about 5 s).
pub const DEFAULT_QUEUE_PACKETS: usize = 512;
/// The capture buffer asked for (100 ns units): 200 ms, so a late wake-up of the capture thread does not lose audio.
pub const DEFAULT_BUFFER_HNS: i64 = 2_000_000;

static DETACHED: AtomicUsize = AtomicUsize::new(0);

/// Activations whose completion never came (their handler was leaked on purpose) and capture threads that did not end in time.
pub fn detached() -> usize {
    DETACHED.load(Ordering::SeqCst)
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Completion {
    tx: Mutex<Option<mpsc::SyncSender<()>>>,
}

impl IActivateAudioInterfaceCompletionHandler_Impl for Completion_Impl {
    fn ActivateCompleted(
        &self,
        _op: windows_core::Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows_core::Result<()> {
        // runs on a worker thread of the audio service's apartment: only signal; the result is read by the waiting thread
        if let Some(tx) = self
            .tx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = tx.try_send(());
        }
        Ok(())
    }
}

/// The QPC position of `GetBuffer` (100 ns units) mapped to [`Instant`] through one reading of both clocks.
#[derive(Debug, Clone, Copy)]
struct QpcAnchor {
    at: Instant,
    qpc_100ns: u64,
}

fn qpc_100ns() -> u64 {
    use windows_sys::Win32::System::Performance::{
        QueryPerformanceCounter, QueryPerformanceFrequency,
    };
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: live locals; the calls only write them (they cannot fail on Windows XP and later).
    unsafe {
        QueryPerformanceCounter(&raw mut c);
        QueryPerformanceFrequency(&raw mut f);
    }
    u64::try_from(
        u128::try_from(c).unwrap_or(0) * 10_000_000 / u128::try_from(f).unwrap_or(1).max(1),
    )
    .unwrap_or(0)
}

impl QpcAnchor {
    /// The tightest of a few paired readings.
    fn new() -> QpcAnchor {
        let mut best: Option<(Duration, QpcAnchor)> = None;
        for _ in 0..7 {
            let a = Instant::now();
            let q = qpc_100ns();
            let b = Instant::now();
            let d = b - a;
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((
                    d,
                    QpcAnchor {
                        at: a + d / 2,
                        qpc_100ns: q,
                    },
                ));
            }
        }
        best.map_or(
            QpcAnchor {
                at: Instant::now(),
                qpc_100ns: qpc_100ns(),
            },
            |(_, x)| x,
        )
    }
    fn instant(&self, qpc_100ns: u64) -> Option<Instant> {
        if qpc_100ns == 0 {
            return None;
        }
        if qpc_100ns >= self.qpc_100ns {
            self.at.checked_add(Duration::from_nanos(
                (qpc_100ns - self.qpc_100ns).saturating_mul(100),
            ))
        } else {
            self.at.checked_sub(Duration::from_nanos(
                (self.qpc_100ns - qpc_100ns).saturating_mul(100),
            ))
        }
    }
}

#[derive(Debug, Default)]
struct Shared {
    /// Events with the moment they were queued (for a packet: the moment it was read from the capture client).
    q: VecDeque<(Instant, AudioEvent)>,
    stats: AudioFeedStats,
    finished: bool,
    /// The start of the latest identity check that passed: packets read before it are released to the recorder, later ones wait for the next check.
    verified_until: Option<Instant>,
}

impl Shared {
    /// The front event may be handed over: an end or loss always, a packet once a later identity check passed.
    fn front_ready(&self) -> bool {
        match self.q.front() {
            None => false,
            Some((_, AudioEvent::Packet(_))) => {
                let (at, _) = &self.q[0];
                self.verified_until.is_some_and(|v| *at <= v)
            }
            Some(_) => true,
        }
    }
}

#[derive(Debug)]
struct Channel {
    m: Mutex<Shared>,
    cv: Condvar,
    capacity: usize,
}

impl Channel {
    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.m.lock().unwrap_or_else(PoisonError::into_inner)
    }
    #[cfg(test)]
    fn push_packet(&self, p: AudioPacket) {
        self.push_packet_at(Instant::now(), p);
    }
    fn push_packet_at(&self, read_at: Instant, p: AudioPacket) {
        let mut s = self.lock();
        let packets =
            s.q.iter()
                .filter(|e| matches!(e.1, AudioEvent::Packet(_)))
                .count();
        if packets >= self.capacity {
            // the recorder is too slow: the OLDEST packet is dropped (counted), the newest kept
            if let Some(pos) =
                s.q.iter()
                    .position(|e| matches!(e.1, AudioEvent::Packet(_)))
                && let Some((_, AudioEvent::Packet(old))) = s.q.remove(pos)
            {
                s.stats.overflow_packets += 1;
                s.stats.overflow_frames += u64::from(old.frames);
            }
        }
        s.q.push_back((read_at, AudioEvent::Packet(p)));
        let n = s.q.len() as u64;
        s.stats.max_queued = s.stats.max_queued.max(n);
        drop(s);
        self.cv.notify_one();
    }
    /// A passed identity check that started at `started`: the packets read before it may be handed over.
    fn verified(&self, started: Instant) {
        let mut s = self.lock();
        s.verified_until = Some(s.verified_until.map_or(started, |v| v.max(started)));
        drop(s);
        self.cv.notify_one();
    }
    /// The end of the source. Packets that no identity check has covered are discarded (counted): their origin is not proven.
    fn push_final(&self, e: AudioEvent) {
        let mut s = self.lock();
        if !s.finished {
            if let AudioEvent::Lost(why) = &e {
                s.stats.lost_reason = Some(why.clone());
            }
            let v = s.verified_until;
            let before = s.q.len();
            let mut frames = 0u64;
            s.q.retain(|(at, ev)| match ev {
                AudioEvent::Packet(p) if v.is_none_or(|v| *at > v) => {
                    frames += u64::from(p.frames);
                    false
                }
                _ => true,
            });
            let dropped = (before - s.q.len()) as u64;
            s.stats.unverified_dropped_packets += dropped;
            s.stats.unverified_dropped_frames += frames;
            let now = Instant::now();
            let is_end = matches!(e, AudioEvent::End);
            s.q.push_back((now, e));
            if !is_end {
                s.q.push_back((now, AudioEvent::End));
            }
            s.finished = true;
        }
        drop(s);
        self.cv.notify_one();
    }
}

/// Configuration of one source.
#[derive(Debug, Clone)]
pub struct LoopbackConfig {
    pub label: String,
    pub target: AudioTarget,
    pub allow: Allowlist,
    /// The process that must be the parent of the source (the test driver).
    pub controller: ProcessIdentity,
    pub queue_packets: usize,
    pub buffer_hns: i64,
}

/// One process loopback source; see the module documentation.
#[derive(Debug)]
pub struct ProcessLoopbackFeed {
    cfg: LoopbackConfig,
    ch: Arc<Channel>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    done_rx: Option<mpsc::Receiver<()>>,
    watcher: Option<JoinHandle<()>>,
    began: bool,
}

impl ProcessLoopbackFeed {
    #[must_use]
    pub fn new(cfg: LoopbackConfig) -> ProcessLoopbackFeed {
        let capacity = cfg.queue_packets.clamp(8, 8192);
        ProcessLoopbackFeed {
            cfg,
            ch: Arc::new(Channel {
                m: Mutex::new(Shared::default()),
                cv: Condvar::new(),
                capacity,
            }),
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
            done_rx: None,
            watcher: None,
            began: false,
        }
    }
}

enum Ready {
    Ok,
    Refused(String),
}

/// An event handle, closed when dropped.
struct EventHandle(HANDLE);

impl Drop for EventHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was created by CreateEventW and is owned only by this value; closed exactly once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Field order matters: the audio clients are released before the event they signal is closed (fields drop in declaration order).
struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: EventHandle,
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: `client` is a valid audio client; stopping a stopped client is harmless. The clients and then the event are released by the fields' drops.
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

fn activate(pid: u32, buffer_hns: i64) -> Result<(Capture, u32), String> {
    // on the heap: if the activation never completes, the parameters are leaked together with the operation (the call may still read them)
    let mut params = Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                // the ONLY mode used anywhere: the target process and its children (never EXCLUDE)
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    });
    // `windows` implements Drop for PROPVARIANT as PropVariantClear, which would hand the blob pointer (`params`, on this stack) to CoTaskMemFree: the
    // variant is therefore NEVER dropped (ManuallyDrop). Found by the first process-loopback run of Task 029 (STATUS_HEAP_CORRUPTION when `activate`
    // returned); see docs/KNOWN_ISSUES.md.
    let mut pv = Box::new(ManuallyDrop::new(PROPVARIANT::default()));
    // SAFETY: writing the active members of a zeroed PROPVARIANT: `vt = VT_BLOB` with a blob that points to the heap copy of `params`, which outlives
    // every use of `pv` (this function waits for the completion, and on a timeout both are leaked); `pv` is never cleared (ManuallyDrop above).
    unsafe {
        let inner = &mut *pv.Anonymous.Anonymous;
        inner.vt = VT_BLOB;
        inner.Anonymous.blob = BLOB {
            cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            pBlobData: (&raw mut *params).cast::<u8>(),
        };
    }
    let (tx, rx) = mpsc::sync_channel::<()>(1);
    let handler: IActivateAudioInterfaceCompletionHandler = Completion {
        tx: Mutex::new(Some(tx)),
    }
    .into();
    // SAFETY: the device path is a static wide string; the IID is a live constant; `pv` is a valid VT_BLOB PROPVARIANT (above); `handler` is a live agile
    // COM object that the call keeps a reference to until it has called it.
    let op = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&raw const **pv),
            &handler,
        )
    }
    .map_err(|e| format!("ActivateAudioInterfaceAsync: {e}"))?;
    match rx.recv_timeout(ACTIVATION_TIMEOUT) {
        Ok(()) => {}
        Err(_) => {
            // the completion has not run: the handler and the operation must not be released before it does (documented rule) - leak them, counted
            std::mem::forget(handler);
            std::mem::forget(op);
            std::mem::forget(pv);
            std::mem::forget(params);
            DETACHED.fetch_add(1, Ordering::SeqCst);
            return Err(format!(
                "the activation did not complete within {} s",
                ACTIVATION_TIMEOUT.as_secs()
            ));
        }
    }
    let mut hr = HRESULT(0);
    let mut unk: Option<IUnknown> = None;
    // SAFETY: the completion has run, so the result is available; both out-pointers refer to live locals.
    unsafe { op.GetActivateResult(&raw mut hr, &raw mut unk) }
        .map_err(|e| format!("GetActivateResult: {e}"))?;
    hr.ok().map_err(|e| format!("the activation failed: {e}"))?;
    let client: IAudioClient = unk
        .ok_or("the activation returned no interface")?
        .cast()
        .map_err(|e| format!("IAudioClient: {e}"))?;
    let fmt = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: CHANNELS as u16,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * BYTES_PER_FRAME as u32,
        nBlockAlign: BYTES_PER_FRAME as u16,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
        | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    // SAFETY: `client` is a fresh, uninitialised audio client; `fmt` is a complete WAVEFORMATEX (cbSize 0) that lives across the call.
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            flags,
            buffer_hns,
            0,
            &raw const fmt,
            None,
        )
    }
    .map_err(|e| format!("IAudioClient::Initialize: {e}"))?;
    // GetBufferSize is not called: on the process loopback client it reports a meaningless value (first run of Task 029: 2651625712 frames)
    let buffer_frames = 0u32;
    // SAFETY: default security, auto-reset, initially not signalled, unnamed.
    let raw_event = unsafe { CreateEventW(None, false, false, None) }
        .map_err(|e| format!("CreateEventW: {e}"))?;
    let event = EventHandle(raw_event);
    // SAFETY: initialised client; `event` is a valid event handle owned by the returned `Capture` (closed after the client is released).
    let capture = unsafe {
        client
            .SetEventHandle(event.0)
            .and_then(|()| client.GetService::<IAudioCaptureClient>())
    }
    .map_err(|e| format!("capture client: {e}"))?;
    // the completion has run: the operation and the handler may be released now
    drop(op);
    drop(handler);
    Ok((
        Capture {
            client,
            capture,
            event,
        },
        buffer_frames,
    ))
}

/// Reads every packet that is ready. Returns `Err` on a capture error (the source is then lost).
/// `counted`: frames delivered so far by this stream (the position used for the drift estimate when the client reports none - the process loopback
/// client of the first Task 029 runs reported a device position of 0 for every packet).
fn drain(c: &Capture, anchor: &QpcAnchor, ch: &Channel, counted: &mut u64) -> Result<(), String> {
    for _ in 0..10_000 {
        // SAFETY: valid capture client used only on this thread.
        let next = unsafe { c.capture.GetNextPacketSize() }
            .map_err(|e| format!("GetNextPacketSize: {e}"))?;
        if next == 0 {
            return Ok(());
        }
        let mut data: *mut u8 = std::ptr::null_mut();
        let (mut frames, mut flags, mut dev, mut qpc) = (0u32, 0u32, 0u64, 0u64);
        // SAFETY: all out-pointers refer to live locals; on AUDCLNT_S_BUFFER_EMPTY nothing is written and `frames` stays 0.
        unsafe {
            c.capture.GetBuffer(
                &raw mut data,
                &raw mut frames,
                &raw mut flags,
                Some(&raw mut dev),
                Some(&raw mut qpc),
            )
        }
        .map_err(|e| format!("GetBuffer: {e}"))?;
        if frames == 0 {
            return Ok(());
        }
        let got = Instant::now();
        let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0;
        let null = !silent && data.is_null();
        let samples: Vec<i16> = if silent || null {
            Vec::new() // a silent packet's data is never read
        } else {
            let bytes = frames as usize * BYTES_PER_FRAME;
            // SAFETY: GetBuffer returned a packet of `frames` frames in the format the client was initialised with (16-bit stereo, 4 bytes a frame),
            // valid until ReleaseBuffer below; it is read as bytes (no alignment assumption) and copied out before the release.
            let raw = unsafe { std::slice::from_raw_parts(data.cast_const(), bytes) };
            raw.as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b))
                .collect()
        };
        // SAFETY: releases exactly the packet obtained above, in full, on the same thread.
        unsafe { c.capture.ReleaseBuffer(frames) }.map_err(|e| format!("ReleaseBuffer: {e}"))?;
        let at = anchor.instant(qpc);
        {
            let mut s = ch.lock();
            if s.stats.packets < 3 {
                eprintln!(
                    "packet {}: frames {frames} flags {flags:#x} device position {dev} qpc {qpc} (now {}) data {}",
                    s.stats.packets,
                    qpc_100ns(),
                    if data.is_null() { "null" } else { "present" }
                );
            }
            s.stats.packets += 1;
            s.stats.frames += u64::from(frames);
            s.stats.max_packet_frames = s.stats.max_packet_frames.max(u64::from(frames));
            if silent {
                s.stats.silent_packets += 1;
            }
            if null {
                s.stats.null_data_packets += 1;
            }
            if at.is_none() {
                s.stats.untimed_packets += 1;
            }
            if let Some(a) = at {
                let lag =
                    u64::try_from(got.saturating_duration_since(a).as_micros()).unwrap_or(u64::MAX);
                s.stats.lag_min_us = if s.stats.packets == 1 {
                    lag
                } else {
                    s.stats.lag_min_us.min(lag)
                };
                s.stats.lag_max_us = s.stats.lag_max_us.max(lag);
            }
            let us = u64::try_from(got.elapsed().as_micros()).unwrap_or(u64::MAX);
            s.stats.max_handover_us = s.stats.max_handover_us.max(us);
        }
        let position = if dev != 0 { dev } else { *counted };
        *counted += u64::from(frames);
        ch.push_packet_at(
            got,
            AudioPacket {
                frames,
                samples,
                silent: silent || null,
                at,
                device_position: position,
                discontinuity: flags & (AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32) != 0,
                timestamp_error: flags & (AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32) != 0,
            },
        );
    }
    Ok(())
}

/// The capture thread of one source.
fn capture_thread(
    cfg: &LoopbackConfig,
    ch: &Channel,
    stop: &AtomicBool,
    lost: &Mutex<Option<String>>,
    ready: &mpsc::SyncSender<Ready>,
) {
    let mut cache = HashCache::default();
    let check = |cache: &mut HashCache, when: &str| -> Result<(), String> {
        identity::check(&cfg.target, &cfg.allow, cfg.controller, cache)
            .map(|_| ())
            .map_err(|r| format!("{when}: {r}"))
    };
    if let Err(e) = check(&mut cache, "before the activation") {
        let _ = ready.send(Ready::Refused(e));
        return;
    }
    // SAFETY: initialises COM for this thread (multithreaded apartment); balanced by CoUninitialize at the end of this function.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if com.is_err() {
        let _ = ready.send(Ready::Refused(format!("CoInitializeEx: {com:?}")));
        return;
    }
    let t = Instant::now();
    eprintln!("[{}] activating", cfg.label);
    let result = activate(cfg.target.pid, cfg.buffer_hns).and_then(|(c, frames)| {
        eprintln!(
            "[{}] activated and initialised: buffer {frames} frames",
            cfg.label
        );
        // the process may have ended or its id been recycled while the activation ran
        check(&mut cache, "after the activation")?;
        // SAFETY: initialised client with its event handle set.
        unsafe { c.client.Start() }.map_err(|e| format!("IAudioClient::Start: {e}"))?;
        let first = Instant::now();
        check(&mut cache, "before the first samples")?;
        ch.verified(first);
        Ok((c, frames))
    });
    let capture = match result {
        Ok((c, frames)) => {
            let activation_ms = u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX);
            {
                let mut s = ch.lock();
                s.stats.activation_ms = activation_ms;
                s.stats.buffer_frames = u64::from(frames);
                s.stats.format = format!("pcm s16le {RATE} Hz {CHANNELS} ch (AUTOCONVERTPCM)");
                s.stats.identity_checks += 3;
            }
            let _ = ready.send(Ready::Ok);
            Some(c)
        }
        Err(e) => {
            eprintln!("[{}] refused: {e}", cfg.label);
            let _ = ready.send(Ready::Refused(e));
            None
        }
    };
    if let Some(c) = capture {
        let anchor = QpcAnchor::new();
        let mut counted = 0u64;
        let end = loop {
            // SAFETY: `c.event` is a valid event handle for the life of `c`.
            let w = unsafe { WaitForSingleObject(c.event.0, 50) };
            ch.lock().stats.wakeups += 1;
            if w == WAIT_OBJECT_0
                && let Err(e) = drain(&c, &anchor, ch, &mut counted)
            {
                break AudioEvent::Lost(e);
            }
            if let Some(why) = lost.lock().unwrap_or_else(PoisonError::into_inner).clone() {
                break AudioEvent::Lost(why);
            }
            if stop.load(Ordering::Relaxed) {
                // what is still in the buffer at the stop is taken (bounded), then one last identity check covers it
                let _ = drain(&c, &anchor, ch, &mut counted);
                let last = Instant::now();
                match check(&mut cache, "at the stop") {
                    Ok(()) => {
                        ch.verified(last);
                        break AudioEvent::End;
                    }
                    Err(e) => break AudioEvent::Lost(e),
                }
            }
        };
        eprintln!("[{}] capture ends: {end:?}", cfg.label);
        drop(c);
        ch.push_final(end);
    } else {
        ch.push_final(AudioEvent::End);
    }
    // SAFETY: balances the successful CoInitializeEx above; every COM object of this thread was released before.
    unsafe { CoUninitialize() };
}

impl AudioFeed for ProcessLoopbackFeed {
    fn label(&self) -> String {
        self.cfg.label.clone()
    }

    fn begin(&mut self) -> Result<(), RecError> {
        if self.began {
            return Err(RecError("the source was already started".into()));
        }
        self.began = true;
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Ready>(1);
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let lost = Arc::new(Mutex::new(None::<String>));
        let (cfg, ch, stop, lost2) = (
            self.cfg.clone(),
            Arc::clone(&self.ch),
            Arc::clone(&self.stop),
            Arc::clone(&lost),
        );
        let h = std::thread::Builder::new()
            .name(format!("mf-audio-cap-{}", self.cfg.label))
            .spawn(move || {
                capture_thread(&cfg, &ch, &stop, &lost2, &ready_tx);
                let _ = done_tx.send(());
            })
            .map_err(|e| RecError(format!("the capture thread could not start: {e}")))?;
        self.thread = Some(h);
        self.done_rx = Some(done_rx);
        match ready_rx.recv_timeout(ACTIVATION_TIMEOUT + Duration::from_secs(5)) {
            Ok(Ready::Ok) => {}
            Ok(Ready::Refused(why)) => {
                self.stop();
                return Err(RecError(why));
            }
            Err(_) => {
                self.stop();
                return Err(RecError("the capture did not become ready in time".into()));
            }
        }
        // the watcher: the identity of the source and its tree, every 250 ms, for as long as the capture runs
        let (cfg, stop, ch) = (
            self.cfg.clone(),
            Arc::clone(&self.stop),
            Arc::clone(&self.ch),
        );
        let w = std::thread::Builder::new()
            .name(format!("mf-audio-watch-{}", self.cfg.label))
            .spawn(move || {
                let mut cache = HashCache::default();
                while !stop.load(Ordering::Relaxed) && !ch.lock().finished {
                    std::thread::sleep(WATCH_PERIOD);
                    let started = Instant::now();
                    let r = identity::check(&cfg.target, &cfg.allow, cfg.controller, &mut cache);
                    ch.lock().stats.identity_checks += 1;
                    if r.is_ok() {
                        ch.verified(started);
                    }
                    if let Err(e) = r {
                        *lost.lock().unwrap_or_else(PoisonError::into_inner) =
                            Some(format!("while capturing: {e}"));
                        break;
                    }
                }
            });
        match w {
            Ok(w) => self.watcher = Some(w),
            Err(e) => {
                self.stop();
                return Err(RecError(format!("the identity watch could not start: {e}")));
            }
        }
        Ok(())
    }

    fn next(&mut self, timeout: Duration) -> AudioEvent {
        let mut s = self.ch.lock();
        if !s.front_ready() && !timeout.is_zero() {
            s = self
                .ch
                .cv
                .wait_timeout_while(s, timeout, |s| !s.front_ready())
                .map(|(g, _)| g)
                .unwrap_or_else(|e| e.into_inner().0);
        }
        if s.front_ready() {
            return s.q.pop_front().map_or(AudioEvent::Idle, |(_, e)| e);
        }
        if s.q.is_empty() && (s.finished || !self.began) {
            AudioEvent::End
        } else {
            AudioEvent::Idle
        }
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(rx) = self.done_rx.take() {
            match rx.recv_timeout(Duration::from_secs(3)) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                    if let Some(h) = self.thread.take() {
                        let _ = h.join();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    // a COM call that does not return: the thread is left behind (counted), never waited for forever
                    DETACHED.fetch_add(1, Ordering::SeqCst);
                    self.thread = None;
                }
            }
        }
        if let Some(w) = self.watcher.take() {
            let _ = w.join();
        }
        // a capture thread that was left behind never pushed its end: whatever no check covered is discarded, then the end
        self.ch.push_final(AudioEvent::End);
    }

    fn stats(&self) -> AudioFeedStats {
        self.ch.lock().stats.clone()
    }
}

impl Drop for ProcessLoopbackFeed {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkt(n: u32) -> AudioPacket {
        AudioPacket {
            frames: n,
            samples: vec![0; n as usize * 2],
            ..AudioPacket::default()
        }
    }

    #[test]
    fn the_queue_is_bounded_drops_the_oldest_packet_counts_it_and_never_drops_the_end() {
        let ch = Channel {
            m: Mutex::new(Shared::default()),
            cv: Condvar::new(),
            capacity: 8,
        };
        for i in 0..20u32 {
            ch.push_packet(pkt(100 + i));
        }
        ch.verified(Instant::now());
        ch.push_final(AudioEvent::Lost("gone".into()));
        let s = ch.lock();
        let frames: Vec<u32> =
            s.q.iter()
                .filter_map(|(_, e)| match e {
                    AudioEvent::Packet(p) => Some(p.frames),
                    _ => None,
                })
                .collect();
        assert_eq!(
            frames,
            (112..120).collect::<Vec<_>>(),
            "the newest 8 packets stay, in order"
        );
        assert_eq!(s.stats.overflow_packets, 12);
        assert_eq!(s.stats.overflow_frames, u64::from((100..112).sum::<u32>()));
        assert!(s.stats.max_queued <= 8);
        assert_eq!(s.stats.unverified_dropped_packets, 0);
        assert!(matches!(s.q.back(), Some((_, AudioEvent::End))));
        assert_eq!(s.stats.lost_reason.as_deref(), Some("gone"));
    }

    #[test]
    fn a_packet_is_handed_over_only_after_a_later_identity_check_and_unverified_packets_are_discarded_at_the_end()
     {
        let mut f = ProcessLoopbackFeed::new(LoopbackConfig {
            label: "x".into(),
            target: AudioTarget {
                pid: 0,
                created: 0,
                exe: "x.exe".into(),
                sha256: String::new(),
            },
            allow: Allowlist::default(),
            controller: ProcessIdentity::current(),
            queue_packets: DEFAULT_QUEUE_PACKETS,
            buffer_hns: DEFAULT_BUFFER_HNS,
        });
        f.began = true;
        let t0 = Instant::now();
        f.ch.push_packet_at(t0, pkt(480));
        // no check yet: held back
        assert!(matches!(f.next(Duration::from_millis(5)), AudioEvent::Idle));
        // a check that started after the packet was read releases it
        f.ch.verified(t0 + Duration::from_millis(1));
        assert!(matches!(f.next(Duration::ZERO), AudioEvent::Packet(p) if p.frames == 480));
        // a packet read after the last good check, then a loss: discarded and counted, the loss and the end are delivered
        f.ch.push_packet_at(t0 + Duration::from_millis(50), pkt(480));
        f.ch.push_final(AudioEvent::Lost("foreign process in the tree".into()));
        assert!(matches!(f.next(Duration::ZERO), AudioEvent::Lost(_)));
        assert!(matches!(f.next(Duration::ZERO), AudioEvent::End));
        let st = f.stats();
        assert_eq!(
            (st.unverified_dropped_packets, st.unverified_dropped_frames),
            (1, 480)
        );
    }

    #[test]
    fn a_feed_that_never_began_ends_at_once_and_stop_is_idempotent() {
        let me = ProcessIdentity::current();
        let mut f = ProcessLoopbackFeed::new(LoopbackConfig {
            label: "x".into(),
            target: AudioTarget {
                pid: 0,
                created: 0,
                exe: "x.exe".into(),
                sha256: String::new(),
            },
            allow: Allowlist::default(),
            controller: me,
            queue_packets: DEFAULT_QUEUE_PACKETS,
            buffer_hns: DEFAULT_BUFFER_HNS,
        });
        assert!(matches!(f.next(Duration::ZERO), AudioEvent::End));
        f.stop();
        f.stop();
        // a target without a creation time is refused before anything is activated
        assert!(f.begin().is_err());
        assert_eq!(detached(), 0);
    }

    #[test]
    fn qpc_positions_map_to_instants_both_ways_and_zero_means_untimed() {
        let a = QpcAnchor::new();
        assert!(a.instant(0).is_none());
        let later = a.instant(a.qpc_100ns + 10_000).expect("later");
        assert_eq!(later.duration_since(a.at), Duration::from_millis(1));
        let earlier = a.instant(a.qpc_100ns - 10_000).expect("earlier");
        assert_eq!(a.at.duration_since(earlier), Duration::from_millis(1));
    }
}
