//! The session: one supervised FFmpeg process, the writer thread that feeds it, the watcher that turns closed fragments into model segments, rotation
//! (the model decides, this code deletes), and the shared state the exports use.

use crate::avi::{AviSpec, AviWriter};
use crate::guard;
use crate::isobmff::{self, FragmentInfo, InitInfo};
use crate::types::{
    EncoderKind, EngineConfig, EngineError, EngineState, EngineStats, MediaProvider, SaveReport,
    SlotResult,
};
use proc_job::Job;
use replay_buffer::{Buffer, Evicted, Limits, SessionId, Us};
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A closed, verified fragment that the model knows about.
#[derive(Debug, Clone)]
pub(crate) struct SegFile {
    pub(crate) file_no: u64,
    pub(crate) path: PathBuf,
    pub(crate) bytes: u64,
    pub(crate) start_us: Us,
    pub(crate) end_us: Us,
    pub(crate) info: FragmentInfo,
    /// The first picture (slot) of the fragment and the pictures it holds; the decoded-sample position of its first audio packet and the samples it holds.
    pub(crate) slot0: u64,
    pub(crate) frames: u32,
    pub(crate) audio_sample0: u64,
    pub(crate) audio_samples: u64,
    /// A checksum of the bytes the watcher verified: an export that reads different bytes (a damaged or replaced file) fails instead of using them.
    pub(crate) hash: u64,
}

#[derive(Debug)]
pub(crate) struct Shared {
    pub(crate) state: EngineState,
    pub(crate) buffer: Buffer,
    pub(crate) session: SessionId,
    pub(crate) segs: HashMap<u64, SegFile>,
    pub(crate) init: Option<(Vec<u8>, InitInfo)>,
    pub(crate) first_base: Option<u64>,
    pub(crate) next_file: u64,
    pub(crate) stats: EngineStats,
    pub(crate) pending_deletes: Vec<(PathBuf, u64)>,
    pub(crate) events: VecDeque<String>,
    pub(crate) last_fragment_at: Option<Instant>,
    pub(crate) export_bytes_in_progress: u64,
    pub(crate) reports: Vec<SaveReport>,
}

impl Shared {
    pub(crate) fn event(&mut self, text: String) {
        if self.events.len() >= 256 {
            self.events.pop_front();
        }
        self.events.push_back(text);
    }
}

#[derive(Debug)]
pub(crate) struct Inner {
    pub(crate) cfg: EngineConfig,
    pub(crate) dir: PathBuf,
    pub(crate) origin: Instant,
    pub(crate) shared: Mutex<Shared>,
    pub(crate) stopping: AtomicBool,
    pub(crate) cancel_exports: AtomicBool,
    pub(crate) job: Mutex<Option<Arc<Job>>>,
    pub(crate) calls: AtomicU64,
    pub(crate) active_exports: AtomicU64,
    /// Test hook: a controlled delay of the export path (milliseconds), applied after the clip is resolved and pinned.
    pub(crate) export_delay_ms: AtomicU64,
    /// Test hook: the fragment with this file number (+ 1; 0 = none) is treated as damaged when it is found (a controlled gap).
    pub(crate) drop_fragment: AtomicU64,
    /// Test hook: the strategy of the next exports (0 = the configured one, 1 = whole fragments, 2 = exact, 3 = full re-encode).
    pub(crate) strategy_override: AtomicU64,
    /// Test hook: the audio mode of the next exact exports (0 = the default of the engine, 1.. = [`crate::AudioMode`] in declaration order).
    pub(crate) audio_mode_override: AtomicU64,
    pub(crate) done: (Mutex<bool>, Condvar),
}

impl Inner {
    /// The audio mode of the exact exports: the default of the engine unless a test chose another.
    pub(crate) fn audio_mode(&self) -> crate::AudioMode {
        match self.audio_mode_override.load(Ordering::SeqCst) {
            1 => crate::AudioMode::Combined,
            2 => crate::AudioMode::CombinedAudioFeed,
            3 => crate::AudioMode::PerTrack,
            4 => crate::AudioMode::PerTrackAudioFeed,
            _ => crate::DEFAULT_AUDIO_MODE,
        }
    }

    /// The strategy of the exports: the configured one unless a test chose another.
    pub(crate) fn strategy(&self) -> crate::ExportStrategy {
        match self.strategy_override.load(Ordering::SeqCst) {
            1 => crate::ExportStrategy::WholeFragments,
            2 => crate::ExportStrategy::Exact,
            3 => crate::ExportStrategy::FullReencode,
            _ => self.cfg.strategy,
        }
    }
}

/// The running session.
#[derive(Debug)]
pub struct Engine {
    pub(crate) inner: Arc<Inner>,
    writer: Option<JoinHandle<()>>,
    watcher: Option<JoinHandle<()>>,
    child: Arc<Mutex<Option<Child>>>,
}

/// Records one FFmpeg/ffprobe start (the call budget of the experiments).
pub(crate) fn log_call(cfg: &EngineConfig, calls: &AtomicU64, tag: &str) {
    let n = calls.fetch_add(1, Ordering::Relaxed) + 1;
    if let Some(p) = &cfg.call_log
        && let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(p)
    {
        let _ = writeln!(f, "{{\"engine_call\":{n},\"tag\":\"{tag}\"}}");
    }
}

/// The FFmpeg arguments of a session (pure, so it is tested without starting anything).
#[must_use]
pub fn session_args(cfg: &EngineConfig, dir: &Path) -> Vec<OsString> {
    let gop = cfg.fps * cfg.fragment_seconds;
    let kbps = cfg.video_kbps.max(100);
    let mut a: Vec<String> = [
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-f",
        "avi",
        "-i",
        "pipe:0",
        "-map",
        "0:v",
    ]
    .map(String::from)
    .to_vec();
    for i in 0..cfg.tracks.len() {
        a.extend(["-map".to_string(), format!("0:a:{i}")]);
    }
    a.extend(
        [
            "-vf",
            "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p",
            "-c:v",
        ]
        .map(String::from),
    );
    a.push(cfg.encoder.codec().to_string());
    match cfg.encoder {
        EncoderKind::Nvenc => {
            a.extend(["-preset", "p4", "-rc", "cbr", "-bf", "0"].map(String::from))
        }
        EncoderKind::OpenH264 => a.extend(["-rc_mode", "bitrate"].map(String::from)),
    }
    a.extend([
        "-b:v".to_string(),
        format!("{kbps}k"),
        "-maxrate".to_string(),
        format!("{}k", kbps + kbps / 10),
        "-bufsize".to_string(),
        format!("{kbps}k"),
        "-colorspace".to_string(),
        "bt709".to_string(),
        "-color_primaries".to_string(),
        "bt709".to_string(),
        "-color_trc".to_string(),
        "bt709".to_string(),
        "-color_range".to_string(),
        "tv".to_string(),
        "-g".to_string(),
        gop.to_string(),
        "-forced-idr".to_string(),
        "1".to_string(),
        "-force_key_frames".to_string(),
        format!("expr:gte(t,n_forced*{})", cfg.fragment_seconds),
        "-c:a".to_string(),
        "aac".to_string(),
        "-b:a".to_string(),
        "128k".to_string(),
        "-ar".to_string(),
        "48000".to_string(),
        "-ac".to_string(),
        "2".to_string(),
    ]);
    for (i, name) in cfg.tracks.iter().enumerate() {
        let safe: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        a.extend([
            format!("-metadata:s:a:{i}"),
            format!("title={safe}"),
            format!("-metadata:s:a:{i}"),
            format!("handler_name=mf-track-{safe}"),
        ]);
    }
    a.extend(
        [
            "-f",
            "hls",
            "-hls_time",
            &cfg.fragment_seconds.to_string(),
            "-hls_segment_type",
            "fmp4",
            "-hls_flags",
            "independent_segments+temp_file+omit_endlist",
            "-hls_list_size",
            "5",
            "-hls_fmp4_init_filename",
            "init.mp4",
            "-hls_segment_filename",
        ]
        .map(String::from),
    );
    let d = dir.to_string_lossy().replace('\\', "/");
    a.push(format!("{d}/seg_%08d.m4s"));
    a.push(format!("{d}/index.m3u8"));
    a.into_iter().map(OsString::from).collect()
}

/// Confirms the encoder with a real one-frame encode (never "listed, therefore available"). One FFmpeg call.
pub fn probe_encoder(cfg: &EngineConfig, calls: &AtomicU64) -> Result<(), EngineError> {
    log_call(cfg, calls, "probe-encoder");
    let out = Command::new(&cfg.ffmpeg)
        .args([
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg("color=c=black:s=640x360:r=60:d=0.1")
        .args([
            "-frames:v",
            "1",
            "-c:v",
            cfg.encoder.codec(),
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| EngineError::EncoderUnavailable(format!("cannot start: {e}")))?;
    if out.status.success() {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&out.stderr);
        Err(EngineError::EncoderUnavailable(
            msg.lines()
                .last()
                .unwrap_or("encoder failed")
                .chars()
                .take(160)
                .collect(),
        ))
    }
}

fn read_playlist_names(dir: &Path) -> Vec<String> {
    fs::read_to_string(dir.join("index.m3u8"))
        .map(|t| {
            t.lines()
                .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
                .map(|l| l.trim().to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn us_of(ticks: u64, timescale: u32) -> Us {
    (u128::from(ticks) * 1_000_000 / u128::from(timescale.max(1))) as Us
}

/// Deletes what the model has rotated out. A failed deletion is kept and retried (and counted); the bytes stay accounted until the file is gone.
pub(crate) fn apply_evictions(g: &mut Shared, evicted: Vec<Evicted>) {
    for e in evicted {
        g.stats.evicted += 1;
        if let Some(seg) = g.segs.remove(&e.no.0) {
            match fs::remove_file(&seg.path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {
                    g.stats.delete_failures += 1;
                    g.pending_deletes.push((seg.path, seg.bytes));
                }
            }
        }
    }
}

fn retry_deletes(g: &mut Shared) {
    let pending = std::mem::take(&mut g.pending_deletes);
    for (p, b) in pending {
        match fs::remove_file(&p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => g.pending_deletes.push((p, b)),
        }
    }
}

fn write_index(inner: &Inner, g: &Shared) {
    let mut text = String::from("mf-replay-index 1\n");
    text.push_str(&format!("session {}\n", g.session.0));
    let mut segs: Vec<&SegFile> = g.segs.values().collect();
    segs.sort_by_key(|s| s.file_no);
    for s in segs {
        text.push_str(&format!(
            "seg {} {} {} {}\n",
            s.file_no, s.start_us, s.end_us, s.bytes
        ));
    }
    let tmp = inner.dir.join("index.mfri.tmp");
    if fs::write(&tmp, text).is_ok() {
        let _ = fs::rename(&tmp, inner.dir.join("index.mfri"));
    }
}

/// One pass of the watcher: accepts the next closed fragments. Returns true when something was accepted.
pub(crate) fn scan_fragments(inner: &Inner) -> bool {
    let mut accepted_any = false;
    loop {
        let (next, have_init) = {
            let g = lock(&inner.shared);
            (g.next_file, g.init.is_some())
        };
        let name = format!("seg_{next:08}.m4s");
        let path = inner.dir.join(&name);
        let Ok(meta) = fs::metadata(&path) else {
            // a fragment further on while this one is missing for a while: the number is a gap (counted), never waited for forever
            let later = inner.dir.join(format!("seg_{:08}.m4s", next + 1));
            if later.exists() {
                let mut g = lock(&inner.shared);
                g.stats.fragments_rejected += 1;
                g.event(format!("fragment-gap {next}"));
                g.next_file += 1;
                accepted_any = true;
                continue;
            }
            break;
        };
        if inner.drop_fragment.load(Ordering::SeqCst) == next + 1 {
            let mut g = lock(&inner.shared);
            g.stats.fragments_rejected += 1;
            g.event(format!("fragment-dropped-by-test {next}"));
            g.next_file += 1;
            let _ = fs::remove_file(&path);
            accepted_any = true;
            continue;
        }
        // evidence 1: the playlist lists it (written after the segment file was closed); evidence 2: the boxes tile the file exactly
        if !read_playlist_names(&inner.dir).contains(&name) {
            break;
        }
        let Ok(data) = fs::read(&path) else { break };
        // the checksum is computed here, outside the shared lock (a fragment of a high-bitrate session is megabytes)
        let hash = crate::isobmff::fnv1a(&data);
        let info = match isobmff::parse_fragment(&data) {
            Ok(i) if i.bytes == meta.len() => i,
            Ok(_) | Err(_) => {
                let old = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.elapsed().ok())
                    .is_some_and(|d| d > Duration::from_secs(3));
                if old {
                    let mut g = lock(&inner.shared);
                    g.stats.fragments_rejected += 1;
                    g.event(format!("fragment-damaged {next}"));
                    g.next_file += 1;
                    let _ = fs::remove_file(&path);
                    accepted_any = true;
                    continue;
                }
                break;
            }
        };
        if !have_init {
            let Ok(bytes) = fs::read(inner.dir.join("init.mp4")) else {
                break;
            };
            match isobmff::parse_init(&bytes) {
                Ok(i) => lock(&inner.shared).init = Some((bytes, i)),
                Err(_) => break,
            }
        }
        let mut g = lock(&inner.shared);
        let Some((_, init)) = g.init.clone() else {
            break;
        };
        let Some(video) = init.video() else {
            g.state = EngineState::Fault("init-without-video".into());
            break;
        };
        let Some(vf) = info.track(video.id) else {
            g.stats.fragments_rejected += 1;
            g.event(format!("fragment-without-video {next}"));
            g.next_file += 1;
            let _ = fs::remove_file(&path);
            accepted_any = true;
            continue;
        };
        if !vf.starts_with_sync {
            g.stats.fragments_rejected += 1;
            g.event(format!("fragment-not-independent {next}"));
            g.next_file += 1;
            let _ = fs::remove_file(&path);
            accepted_any = true;
            continue;
        }
        // the timeline is anchored to the START of the stream even when the first fragments were lost: fragment N nominally starts N fragments in
        let nominal = next * u64::from(inner.cfg.fragment_seconds) * u64::from(video.timescale);
        let base = *g
            .first_base
            .get_or_insert(vf.base_dts.saturating_sub(nominal));
        let start = us_of(vf.base_dts.saturating_sub(base), video.timescale);
        let end = start + us_of(vf.duration, video.timescale);
        let bytes = data.len() as u64;
        // the position of the fragment in pictures and audio samples (exact integers: the grid of the encoder, never a rounded time)
        let tpf = u64::from(video.timescale) / u64::from(inner.cfg.fps.max(1));
        let slot0 = if tpf == 0 {
            0
        } else {
            if !vf.base_dts.is_multiple_of(tpf) {
                g.event(format!("fragment-off-grid {next}: {} % {tpf}", vf.base_dts));
            }
            (vf.base_dts + tpf / 2) / tpf
        };
        let (audio_sample0, audio_samples) = init
            .audio()
            .first()
            .and_then(|a| info.track(a.id).map(|t| (a, t)))
            .map_or((0, 0), |(a, t)| {
                if a.timescale == 48_000 {
                    (t.base_dts, t.duration)
                } else {
                    (0, 0)
                }
            });
        let frames = vf.samples;
        let opened = g.buffer.open_segment(start);
        match opened {
            Ok((no, ev)) => {
                apply_evictions(&mut g, ev);
                let r = g.buffer.append(bytes, end).and_then(|ev| {
                    let more = g.buffer.seal(end)?;
                    Ok((ev, more))
                });
                match r {
                    Ok((ev, more)) => {
                        apply_evictions(&mut g, ev);
                        apply_evictions(&mut g, more);
                        g.segs.insert(
                            no.0,
                            SegFile {
                                file_no: next,
                                path: path.clone(),
                                bytes,
                                start_us: start,
                                end_us: end,
                                info,
                                slot0,
                                frames,
                                audio_sample0,
                                audio_samples,
                                hash,
                            },
                        );
                        g.stats.fragments_accepted += 1;
                        g.last_fragment_at = Some(Instant::now());
                    }
                    Err(e) => {
                        // the segment was opened: it must not stay the open one (every later fragment would be refused)
                        let session = g.session;
                        let _ = g.buffer.mark_damaged(session, no);
                        g.stats.fragments_rejected += 1;
                        g.event(format!("fragment-refused-by-buffer {next}: {e:?}"));
                        let _ = fs::remove_file(&path);
                    }
                }
            }
            Err(e) => {
                g.stats.fragments_rejected += 1;
                g.event(format!("fragment-refused-by-buffer {next}: {e:?}"));
                let _ = fs::remove_file(&path);
            }
        }
        g.next_file += 1;
        accepted_any = true;
    }
    accepted_any
}

impl Engine {
    /// Starts a session: verifies the folder and the encoder, starts the FFmpeg process in a Job Object and the two threads.
    pub fn start(
        cfg: EngineConfig,
        provider: Box<dyn MediaProvider>,
    ) -> Result<Engine, EngineError> {
        cfg.validate()?;
        guard::check_against_library(&cfg.root, &cfg.library_roots)?;
        if !cfg.ffmpeg.is_file() {
            return Err(EngineError::Spawn(
                "ffmpeg is not installed at the pinned path".into(),
            ));
        }
        let calls = AtomicU64::new(0);
        if cfg.verify_encoder {
            probe_encoder(&cfg, &calls)?;
        }
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            ^ (u64::from(std::process::id()) << 40);
        let dir = guard::create_session_dir(&cfg.root, unique)?;
        // a folder written within the last 30 s may be the live session of another instance: never touched
        guard::sweep_stale(&cfg.root, Some(&dir), Duration::from_secs(30));
        let limits = Limits {
            // one fragment more than the history is kept: the audio of the first picture of a full-length clip needs the packet before it (Task 050)
            history: (cfg.history + Duration::from_secs(u64::from(cfg.fragment_seconds)))
                .as_micros() as Us,
            max_bytes: cfg.max_bytes,
            max_segments: cfg.max_segments,
            // every export holds two saves of the model (its range and the audio pre-roll)
            max_saves: cfg.max_saves * 2,
        };
        let mut buffer =
            Buffer::new(limits).map_err(|e| EngineError::Io(format!("limits: {e:?}")))?;
        let (session, _) = buffer.begin_session(provider.source());
        let log = fs::File::create(dir.join("ffmpeg.log"))
            .map_err(|e| EngineError::Io(format!("log: {e}")))?;
        let job = Job::new_kill_on_close()
            .map_err(|e| EngineError::Spawn(format!("job object error {e}")))?;
        let mut cmd = Command::new(&cfg.ffmpeg);
        cmd.args(session_args(&cfg, &dir))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log));
        log_call(&cfg, &calls, "session");
        let mut child = proc_job::spawn_in_job(&job, &mut cmd).map_err(EngineError::Spawn)?;
        let stdin = child.stdin.take();
        let pid = child.id();
        let origin = provider.origin();
        let job = Arc::new(job);
        let stats = EngineStats {
            audio_bytes: vec![0; cfg.tracks.len()],
            encoder_pid: Some(pid),
            encoder_starts: 1,
            ffmpeg_calls: calls.load(Ordering::Relaxed),
            ..EngineStats::default()
        };
        let inner = Arc::new(Inner {
            cfg: cfg.clone(),
            dir: dir.clone(),
            origin,
            shared: Mutex::new(Shared {
                state: EngineState::Running,
                buffer,
                session,
                segs: HashMap::new(),
                init: None,
                first_base: None,
                next_file: 0,
                stats,
                pending_deletes: Vec::new(),
                events: VecDeque::new(),
                last_fragment_at: None,
                export_bytes_in_progress: 0,
                reports: Vec::new(),
            }),
            stopping: AtomicBool::new(false),
            cancel_exports: AtomicBool::new(false),
            job: Mutex::new(Some(Arc::clone(&job))),
            calls,
            active_exports: AtomicU64::new(0),
            export_delay_ms: AtomicU64::new(0),
            drop_fragment: AtomicU64::new(0),
            strategy_override: AtomicU64::new(0),
            audio_mode_override: AtomicU64::new(0),
            done: (Mutex::new(false), Condvar::new()),
        });
        let child = Arc::new(Mutex::new(Some(child)));
        let busy = Arc::new(AtomicU64::new(0));
        let writer = {
            let inner = Arc::clone(&inner);
            let busy = Arc::clone(&busy);
            std::thread::Builder::new()
                .name("mf-replay-writer".into())
                .spawn(move || writer_loop(&inner, provider, stdin, &busy))
                .map_err(|e| EngineError::Spawn(format!("thread: {e}")))?
        };
        let watcher = {
            let inner = Arc::clone(&inner);
            let child = Arc::clone(&child);
            let busy = Arc::clone(&busy);
            std::thread::Builder::new()
                .name("mf-replay-watcher".into())
                .spawn(move || watcher_loop(&inner, &child, &busy))
                .map_err(|e| EngineError::Spawn(format!("thread: {e}")))?
        };
        Ok(Engine {
            inner,
            writer: Some(writer),
            watcher: Some(watcher),
            child,
        })
    }

    #[must_use]
    pub fn state(&self) -> EngineState {
        lock(&self.inner.shared).state.clone()
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.inner.dir
    }

    #[must_use]
    pub fn origin(&self) -> Instant {
        self.inner.origin
    }

    #[must_use]
    pub fn stats(&self) -> EngineStats {
        let g = lock(&self.inner.shared);
        let b = g.buffer.stats();
        let mut s = g.stats.clone();
        s.segments = b.segments;
        s.bytes = b.bytes;
        s.pinned_segments = b.pinned_segments;
        s.active_saves = b.active_saves;
        s.pending_deletes = g.pending_deletes.len();
        s.available_history_us = g.buffer.available_history();
        s.last_fragment_age_ms = g.last_fragment_at.map(|t| t.elapsed().as_millis() as u64);
        s.ffmpeg_calls = self.inner.calls.load(Ordering::Relaxed);
        s
    }

    /// The reports of the exports that have finished (kept bounded).
    #[must_use]
    pub fn reports(&self) -> Vec<SaveReport> {
        lock(&self.inner.shared).reports.clone()
    }

    #[must_use]
    pub fn events(&self) -> Vec<String> {
        lock(&self.inner.shared).events.iter().cloned().collect()
    }

    /// Changes the history to keep. A shorter history rotates the older fragments out at once; a longer one does not bring anything back.
    pub fn set_history(&self, history: Duration) -> Result<(), EngineError> {
        let mut g = lock(&self.inner.shared);
        let ev = g
            .buffer
            .set_history(history.as_micros() as Us)
            .map_err(|e| {
                EngineError::Config(match e {
                    replay_buffer::BufferError::InvalidLength => "history length",
                    _ => "history",
                })
            })?;
        apply_evictions(&mut g, ev);
        Ok(())
    }

    /// Test hook: delays every export (after its range is pinned) by `d`, to exercise overlapping saves and rotation under pins.
    pub fn set_export_delay_for_test(&self, d: Duration) {
        self.inner
            .export_delay_ms
            .store(d.as_millis() as u64, Ordering::SeqCst);
    }

    /// Test hook: chooses the strategy of the exports requested from now on (the measurements compare them on the same material).
    pub fn set_strategy_for_test(&self, s: crate::ExportStrategy) {
        let v = match s {
            crate::ExportStrategy::WholeFragments => 1,
            crate::ExportStrategy::Exact => 2,
            crate::ExportStrategy::FullReencode => 3,
        };
        self.inner.strategy_override.store(v, Ordering::SeqCst);
    }

    /// Test hook: chooses how the audio of the exact exports requested from now on is produced (the measurements compare the modes on the same material).
    pub fn set_audio_mode_for_test(&self, m: crate::AudioMode) {
        let v = match m {
            crate::AudioMode::Combined => 1,
            crate::AudioMode::CombinedAudioFeed => 2,
            crate::AudioMode::PerTrack => 3,
            crate::AudioMode::PerTrackAudioFeed => 4,
        };
        self.inner.audio_mode_override.store(v, Ordering::SeqCst);
    }

    /// Test hook: the fragment with file number `no` is treated as damaged when the watcher finds it (it is deleted and counted): a controlled gap.
    pub fn drop_fragment_for_test(&self, no: u64) {
        self.inner.drop_fragment.store(no + 1, Ordering::SeqCst);
    }

    /// Called when a library folder is added while the session runs: refuses a folder that overlaps the buffer.
    pub fn check_library_folder(&self, folder: &Path) -> Result<(), EngineError> {
        guard::check_against_library(&self.inner.dir, &[folder.to_path_buf()])
    }

    /// Fault injection for tests: terminates ONLY this engine's encoder process (its Job Object), nothing else.
    pub fn kill_encoder_for_test(&self) {
        if let Some(j) = lock(&self.inner.job).as_ref() {
            j.terminate(1);
        }
    }

    /// Ends the session: stops the writer, lets FFmpeg flush the last fragment, finishes (or, after the limit, fails) the running exports, and deletes
    /// the private buffer folder unless the configuration keeps it.
    pub fn stop(mut self, wait_exports: Duration) -> StopReport {
        {
            let mut g = lock(&self.inner.shared);
            if matches!(g.state, EngineState::Running | EngineState::Starting) {
                g.state = EngineState::Stopping;
            }
        }
        self.inner.stopping.store(true, Ordering::SeqCst);
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        // FFmpeg has its input closed: it writes the last fragment and exits
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut exit_code = None;
        loop {
            let mut c = lock(&self.child);
            match c.as_mut().map(Child::try_wait) {
                Some(Ok(Some(s))) => {
                    exit_code = s.code();
                    break;
                }
                Some(Ok(None)) if Instant::now() < deadline => {}
                Some(_) => {
                    if let Some(j) = lock(&self.inner.job).as_ref() {
                        j.terminate(1);
                    }
                    if let Some(ch) = c.as_mut() {
                        let _ = ch.wait();
                    }
                    break;
                }
                None => break,
            }
            drop(c);
            std::thread::sleep(Duration::from_millis(20));
        }
        scan_fragments(&self.inner);
        // the exports: they finish (their tail will not come, so they resolve with an explicit shortfall) or are cancelled after the limit
        let until = Instant::now() + wait_exports;
        while self.inner.active_exports.load(Ordering::SeqCst) > 0 && Instant::now() < until {
            scan_fragments(&self.inner);
            std::thread::sleep(Duration::from_millis(20));
        }
        let cancelled = self.inner.active_exports.load(Ordering::SeqCst);
        if cancelled > 0 {
            self.inner.cancel_exports.store(true, Ordering::SeqCst);
            let until = Instant::now() + Duration::from_secs(10);
            while self.inner.active_exports.load(Ordering::SeqCst) > 0 && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        {
            let (m, cv) = &self.inner.done;
            *lock(m) = true;
            cv.notify_all();
        }
        if let Some(w) = self.watcher.take() {
            let _ = w.join();
        }
        let (stats, reports) = {
            let mut g = lock(&self.inner.shared);
            let _ = g.buffer.end_session();
            g.state = EngineState::Stopped;
            (g.stats.clone(), g.reports.clone())
        };
        *lock(&self.inner.job) = None;
        let mut leftover = 0usize;
        if !self.inner.cfg.keep_buffer {
            if let Ok(rd) = fs::read_dir(&self.inner.dir) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if guard::is_own_file_name(&name) {
                        if fs::remove_file(e.path()).is_err() {
                            leftover += 1;
                        }
                    } else {
                        leftover += 1;
                    }
                }
            }
            if leftover == 0 {
                let _ = fs::remove_dir(&self.inner.dir);
            }
        }
        StopReport {
            encoder_exit_code: exit_code,
            exports_cancelled: cancelled,
            leftover_files: leftover,
            stats,
            reports,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StopReport {
    pub encoder_exit_code: Option<i32>,
    pub exports_cancelled: u64,
    pub leftover_files: usize,
    pub stats: EngineStats,
    pub reports: Vec<SaveReport>,
}

fn writer_loop(
    inner: &Inner,
    mut provider: Box<dyn MediaProvider>,
    stdin: Option<std::process::ChildStdin>,
    busy: &AtomicU64,
) {
    let Some(stdin) = stdin else {
        lock(&inner.shared).state = EngineState::Fault("no-encoder-input".into());
        return;
    };
    let spec = AviSpec {
        width: inner.cfg.width,
        height: inner.cfg.height,
        fps: inner.cfg.fps,
        audio_tracks: inner.cfg.tracks.len() as u32,
    };
    let epoch = Instant::now();
    let Ok(mut avi) = AviWriter::new(stdin, spec) else {
        lock(&inner.shared).state = EngineState::Fault("encoder-pipe-closed".into());
        return;
    };
    let expected_audio = inner.cfg.slot_audio_frames() * crate::avi::AUDIO_FRAME_BYTES;
    while !inner.stopping.load(Ordering::SeqCst) {
        match provider.next_slot() {
            SlotResult::Slot(slot) => {
                if slot.audio.len() != spec.audio_tracks as usize
                    || slot.audio.iter().any(|a| a.len() != expected_audio)
                {
                    lock(&inner.shared).state = EngineState::Fault("provider-slot-shape".into());
                    break;
                }
                busy.store(epoch.elapsed().as_millis() as u64 + 1, Ordering::Relaxed);
                let mut r = avi.write_video(&slot.video);
                if r.is_ok() {
                    for (i, a) in slot.audio.iter().enumerate() {
                        r = avi.write_audio(i, a);
                        if r.is_err() {
                            break;
                        }
                    }
                }
                busy.store(0, Ordering::Relaxed);
                if r.is_err() {
                    let mut g = lock(&inner.shared);
                    if !inner.stopping.load(Ordering::SeqCst)
                        && matches!(g.state, EngineState::Running)
                    {
                        g.state = EngineState::Fault("encoder-pipe-closed".into());
                    }
                    break;
                }
                let mut g = lock(&inner.shared);
                g.stats.frames_written = avi.frames;
                g.stats.audio_bytes.clone_from(&avi.audio_bytes);
            }
            SlotResult::Lost(why) => {
                lock(&inner.shared).state = EngineState::SourceLost(why);
                break;
            }
            SlotResult::Finished => break,
        }
    }
    let _ = avi.flush();
    // dropping the writer closes the pipe: FFmpeg flushes the last fragment
    let mut g = lock(&inner.shared);
    g.stats.frames_written = avi.frames;
    g.stats.audio_bytes.clone_from(&avi.audio_bytes);
}

fn watcher_loop(inner: &Inner, child: &Arc<Mutex<Option<Child>>>, busy: &AtomicU64) {
    let epoch = Instant::now();
    let mut last_index = Instant::now();
    let stall = Duration::from_secs(15);
    loop {
        {
            let (m, _) = &inner.done;
            if *lock(m) {
                break;
            }
        }
        scan_fragments(inner);
        // supervision: an encoder that exits while the session is running is a fault; one that no longer reads its input is terminated
        {
            let mut c = lock(child);
            if let Some(ch) = c.as_mut()
                && let Ok(Some(status)) = ch.try_wait()
            {
                let mut g = lock(&inner.shared);
                if matches!(g.state, EngineState::Running) && !inner.stopping.load(Ordering::SeqCst)
                {
                    g.state = EngineState::Fault(format!(
                        "encoder-exited-{}",
                        status.code().unwrap_or(-1)
                    ));
                }
            }
        }
        let b = busy.load(Ordering::Relaxed);
        if b != 0
            && (epoch.elapsed().as_millis() as u64).saturating_sub(b - 1) > stall.as_millis() as u64
        {
            if let Some(j) = lock(&inner.job).as_ref() {
                j.terminate(1);
            }
            lock(&inner.shared).state = EngineState::Fault("encoder-stalled".into());
        }
        {
            let mut g = lock(&inner.shared);
            retry_deletes(&mut g);
            if last_index.elapsed() > Duration::from_secs(5) {
                write_index(inner, &g);
                last_index = Instant::now();
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let g = lock(&inner.shared);
    write_index(inner, &g);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> EngineConfig {
        EngineConfig {
            ffmpeg: PathBuf::from("ffmpeg.exe"),
            ffprobe: PathBuf::from("ffprobe.exe"),
            root: PathBuf::from("buf"),
            library_roots: vec![],
            width: 1920,
            height: 1080,
            fps: 60,
            tracks: vec!["game".into(), "chat room".into(), "mic".into()],
            video_kbps: 20_000,
            encoder: EncoderKind::Nvenc,
            fragment_seconds: 1,
            history: Duration::from_secs(300),
            max_bytes: 1 << 30,
            max_segments: 500,
            max_saves: 4,
            tail_wait: Duration::from_secs(6),
            export_budget_bytes: 1 << 31,
            call_log: None,
            keep_buffer: false,
            verify_encoder: false,
            strategy: crate::ExportStrategy::WholeFragments,
        }
    }

    #[test]
    fn the_session_command_is_the_approved_pipeline_and_never_deletes_or_uses_the_network() {
        let a: Vec<String> = session_args(&cfg(), Path::new("D:/x/s-1"))
            .iter()
            .map(|s| s.to_string_lossy().to_string())
            .collect();
        let j = a.join(" ");
        for must in [
            "-f avi -i pipe:0",
            "-c:v h264_nvenc",
            "-bf 0",
            "-b:v 20000k",
            "-g 60",
            "-forced-idr 1",
            "-c:a aac",
            "-ar 48000",
            "-hls_time 1",
            "-hls_segment_type fmp4",
            "-hls_list_size 5",
            "independent_segments+temp_file+omit_endlist",
            "-hls_fmp4_init_filename init.mp4",
        ] {
            assert!(j.contains(must), "missing {must}: {j}");
        }
        // one video and one map per audio track, each with its own title; the name is made safe
        assert_eq!(a.iter().filter(|x| x.starts_with("0:a:")).count(), 3);
        assert!(j.contains("title=chat_room"));
        // FFmpeg never deletes (the model is the only source of truth for rotation) and no address of any network is passed
        assert!(!j.contains("delete_segments"));
        for net in ["http", "tcp:", "udp:", "rtmp", "://"] {
            assert!(!j.contains(net), "network {net}");
        }
        // the software encoder is used only when asked for
        let mut c = cfg();
        c.encoder = EncoderKind::OpenH264;
        let s = session_args(&c, Path::new("x"));
        assert!(s.iter().any(|x| x == "libopenh264") && !s.iter().any(|x| x == "h264_nvenc"));
    }

    #[test]
    fn times_are_converted_exactly_and_without_overflow() {
        assert_eq!(us_of(15360, 15360), 1_000_000);
        assert_eq!(us_of(0, 90_000), 0);
        assert!(us_of(u64::MAX / 2, 90_000) > 0);
        assert_eq!(
            us_of(1, 0),
            1_000_000,
            "a zero time scale never divides by zero"
        );
    }

    #[test]
    fn an_invalid_configuration_is_refused_before_anything_starts() {
        let mut c = cfg();
        assert!(c.validate().is_ok());
        c.fps = 7;
        assert!(c.validate().is_err(), "fps must divide 48000");
        let mut c = cfg();
        c.width = 1919;
        assert!(c.validate().is_err());
        let mut c = cfg();
        c.tracks = (0..9).map(|i| format!("t{i}")).collect();
        assert!(c.validate().is_err());
    }
}
