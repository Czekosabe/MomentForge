//! Player session of MomentForge (Phase 03-A): one clip = one `Session` = the video decode thread + presenter of the playback PoC (Media Foundation
//! Source Reader, D3D11) + the backend-independent audio `player::Engine` (one MF decode thread per audio track) + a WASAPI shared-mode output.
//!
//! * The audio engine is the MASTER clock: while playing, the video clock of the PoC is re-anchored to the engine position whenever it drifts by
//!   more than `REANCHOR_MS`. Before the device has really started (priming) the engine position does not move, so the picture does not run ahead.
//! * Sync is measured at ONE stage and reported as such: the media time of a frame handed to the GPU presenter minus the engine position (frames the
//!   audio device has played, `written − buffered`, plus a ≤25 ms wall extrapolation) at that moment. It is NOT a measurement of what leaves the
//!   speaker or the monitor.
//! * Track names are the container's own (`media_core`/`container` metadata) and are shown only when the binding of the track to the backend stream
//!   is verified or follows the measured order rule; otherwise a neutral label is used. No role is ever derived from the track number.
//! * Every failure is contained and explained: an undecodable track stays visible as unavailable, a failing device degrades to silent playback.
//!
//! No `unsafe` here; the unsafe code lives in `audio-win` and in the playback PoC.

#![forbid(unsafe_code)]

use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use audio_win::WasapiOutput;
use playback_poc::clock::HNS_PER_S;
use playback_poc::container::{
    BackendAudio, BindingBasis, Container, TrackKind, TrackMeta, bind_audio, read_container,
};
use playback_poc::media::{AudioSource, FileInfo, Gpu, Kind, inspect};
use playback_poc::player::{
    DETACHED_VIDEO_THREADS, Event as VideoEvent, SharedClock, VideoPlayer, new_clock,
};
use player::sim::SilentOutput;
use player::{
    AudioBlock, AudioOutput, Binding, Engine, EngineCfg, EngineSnapshot, EngineState, Event,
    SeekMode, SeekReport, ShutdownReport, TrackInfo, TrackSlot, TrackSource, TrackStatus,
};

/// Longest wait for the first frame inside `Session::open` (FFmpeg backend).
pub const FIRST_FRAME_WAIT: Duration = Duration::from_millis(2000);

/// Re-anchor the video clock when it differs from the audio position by more than this (ms). Smaller values make the picture follow device jitter,
/// larger ones let it drift visibly.
pub const REANCHOR_MS: i64 = 3;

/// Decoded audio of one Media Foundation stream as a `player::TrackSource`.
#[derive(Debug)]
pub struct MfTrack {
    src: AudioSource,
}

impl TrackSource for MfTrack {
    fn seek(&mut self, t: i64) -> Result<(), String> {
        self.src.seek(t)
    }
    fn read(&mut self) -> Result<Option<AudioBlock>, String> {
        Ok(self.src.read_next()?.map(|b| AudioBlock {
            ts: b.ts,
            data: b.data,
        }))
    }
}

/// Normalised codec name from the container's sample entry / codec id.
#[must_use]
pub fn codec_name(raw: &str) -> String {
    let l = raw.trim().to_ascii_lowercase();
    match l.as_str() {
        "mp4a" | "a_aac" | "aac" => "aac".into(),
        "opus" | "a_opus" => "opus".into(),
        "ac-3" | "a_ac3" | "ac3" => "ac3".into(),
        "ec-3" | "a_eac3" | "eac3" => "eac3".into(),
        "a_vorbis" | "vorbis" => "vorbis".into(),
        "flac" | "a_flac" => "flac".into(),
        "" => "?".into(),
        _ => l,
    }
}

/// Everything learned while opening the audio side of a clip.
#[derive(Debug)]
pub struct OpenedAudio {
    /// One slot per audio track (container order when the binding is known, backend order otherwise).
    pub slots: Vec<TrackSlot>,
    /// How the container tracks were tied to the backend streams.
    pub binding_note: String,
    /// Container (MP4 / Matroska / other).
    pub container: Option<Container>,
    /// Duration in 100 ns from the backend (0 = unknown).
    pub duration: i64,
    /// Time to enumerate and open everything (ms).
    pub open_ms: f64,
    /// Start offset of each track on the container timeline (100 ns), parallel to `slots`; `None` = not reported by this backend (never a guessed 0).
    /// The FFmpeg path reports it from the first packet of each track; the Media Foundation path does not and callers that know it (the editor, from
    /// its demuxer scan) pass it through [`Session::set_audio_start_offsets`].
    pub start_offsets: Vec<Option<i64>>,
}

fn unavailable(ordinal: usize, info: TrackInfo, why: &str) -> TrackSlot {
    let _ = ordinal;
    TrackSlot {
        info,
        source: Err(why.to_string()),
    }
}

/// Opens every audio track of `path` as an independent decoder, bound to its container metadata. The file is enumerated ONCE (`inspect`); each
/// track then opens its own Source Reader by stream index.
pub fn open_audio_tracks(path: &str) -> Result<OpenedAudio, String> {
    let t0 = Instant::now();
    let fi: FileInfo = inspect(path)?;
    let backend: Vec<(u32, BackendAudio)> = fi
        .streams
        .iter()
        .filter(|s| s.kind == Kind::Audio)
        .map(|s| (s.index, s.audio))
        .collect();
    let props: Vec<BackendAudio> = backend.iter().map(|b| b.1).collect();
    let cinfo = read_container(Path::new(path));
    let mut slots = Vec::new();
    let (note, container);
    match &cinfo {
        Ok(ci) if !backend.is_empty() => {
            container = Some(ci.container);
            let meta: Vec<&TrackMeta> = ci
                .tracks
                .iter()
                .filter(|t| t.kind == TrackKind::Audio)
                .collect();
            let b = bind_audio(ci, &props);
            if b.backend_ordinal.is_empty() {
                let BindingBasis::Unverified(why) = &b.basis else {
                    return Err("internal: empty binding without a reason".into());
                };
                note = format!("nazwy ścieżek nie są pokazane: {why}");
                for (j, (idx, (ch, rate))) in backend.iter().enumerate() {
                    slots.push(open_slot(
                        path,
                        *idx,
                        TrackInfo {
                            ordinal: j,
                            container_track_id: 0,
                            name: None,
                            codec: "?".into(),
                            channels: *ch,
                            sample_rate: *rate,
                            language: None,
                            binding: Binding::Unverified(why.clone()),
                        },
                    ));
                }
            } else {
                let how = match &b.basis {
                    BindingBasis::Properties => Binding::Verified(
                        "parametry strumieni dopuszczają dokładnie jedno przypisanie".into(),
                    ),
                    _ => Binding::Rule(
                        "reguła kolejności kontenera (zmierzona na plikach testowych)".into(),
                    ),
                };
                note = match &b.basis {
                    BindingBasis::Properties => {
                        "przypisanie ścieżek zweryfikowane z parametrów".into()
                    }
                    _ => {
                        "przypisanie wg zmierzonej reguły kolejności (parametry ścieżek identyczne)"
                            .into()
                    }
                };
                for (k, m) in meta.iter().enumerate() {
                    let ord = b.backend_ordinal[k];
                    let (idx, _) = backend[ord];
                    slots.push(open_slot(
                        path,
                        idx,
                        TrackInfo {
                            ordinal: k,
                            container_track_id: m.id,
                            name: m.name.clone(),
                            codec: codec_name(&m.codec),
                            channels: m.channels.unwrap_or(0),
                            sample_rate: m.sample_rate.unwrap_or(0),
                            language: m.language.clone(),
                            binding: how.clone(),
                        },
                    ));
                }
            }
        }
        other => {
            container = other.as_ref().ok().map(|c| c.container);
            let why = match other {
                Ok(_) => "brak ścieżek audio".to_string(),
                Err(e) => format!("metadane kontenera niedostępne: {e}"),
            };
            note = format!("nazwy ścieżek nie są pokazane: {why}");
            for (j, (idx, (ch, rate))) in backend.iter().enumerate() {
                slots.push(open_slot(
                    path,
                    *idx,
                    TrackInfo {
                        ordinal: j,
                        container_track_id: 0,
                        name: None,
                        codec: "?".into(),
                        channels: *ch,
                        sample_rate: *rate,
                        language: None,
                        binding: Binding::Unverified(why.clone()),
                    },
                ));
            }
        }
    }
    Ok(OpenedAudio {
        slots,
        binding_note: note,
        container,
        duration: fi.duration,
        open_ms: t0.elapsed().as_secs_f64() * 1e3,
        start_offsets: Vec::new(),
    })
}

fn open_slot(path: &str, stream_index: u32, info: TrackInfo) -> TrackSlot {
    match AudioSource::open_stream(path, stream_index) {
        Ok(src) => TrackSlot {
            info,
            source: Ok(Box::new(MfTrack { src }) as Box<dyn TrackSource>),
        },
        Err(e) => {
            let ord = info.ordinal;
            unavailable(ord, info, &format!("nie można zdekodować ścieżki: {e}"))
        }
    }
}

/// Opens video and audio through FFmpeg: the same `VideoPlayer` (presenter, decode thread, seek selector) and the same `TrackSlot`s/engine as the
/// Media Foundation path, only the decoders differ.
fn open_ffmpeg(
    path: &str,
    gpu: &Gpu,
    o: &player_ffmpeg::FfmpegOptions,
    opts: &OpenOptions,
    clock: SharedClock,
) -> Result<(VideoPlayer, OpenedAudio), String> {
    let t0 = Instant::now();
    let ff = player_ffmpeg::Ffmpeg::load(o)?;
    let probe = ff.probe(path)?;
    let v = probe.video.clone().ok_or("brak strumienia wideo")?;
    let src = ff.open_video(path, gpu, &v)?;
    let evidence = src.evidence();
    let video = VideoPlayer::open_source(
        Box::new(src),
        v.size,
        v.fps,
        v.codec.clone(),
        evidence,
        gpu,
        opts.read_ids,
        clock,
        opts.video_out,
        opts.rgba,
        t0,
    )?;
    let mut slots = Vec::new();
    for a in &probe.audio {
        let info = TrackInfo {
            ordinal: a.ordinal,
            container_track_id: a.id,
            name: a.name.clone(),
            codec: codec_name(&a.codec),
            channels: a.channels,
            sample_rate: a.rate,
            language: a.language.clone(),
            binding: Binding::Verified(
                "demuxer FFmpeg: indeks strumienia = kolejność ścieżek kontenera".into(),
            ),
        };
        slots.push(match ff.open_audio(path, a) {
            Ok(src) => TrackSlot {
                info,
                source: Ok(Box::new(src) as Box<dyn TrackSource>),
            },
            Err(e) => {
                let ord = info.ordinal;
                unavailable(ord, info, &format!("nie można zdekodować ścieżki: {e}"))
            }
        });
    }
    Ok((
        video,
        OpenedAudio {
            slots,
            binding_note: "przypisanie ścieżek przez demuxer FFmpeg (indeks strumienia)".into(),
            container: None,
            duration: probe.duration,
            open_ms: t0.elapsed().as_secs_f64() * 1e3,
            start_offsets: probe.audio.iter().map(|a| a.start).collect(),
        },
    ))
}

/// Which output to use.
#[derive(Debug)]
pub enum OutputChoice {
    /// A caller-supplied output (a capturing simulated device in measurements).
    Custom(Box<dyn AudioOutput>),
    /// The default multimedia render endpoint (WASAPI shared mode).
    Default,
    /// A specific endpoint id (see `audio_win::list_endpoints`).
    Endpoint(String),
    /// No device: wall-time silent output (tests, "no sound").
    Silent,
}

/// Which decoder backend a session uses. Chosen explicitly by the caller; a failing backend is an error, never silently replaced by the other one.
#[derive(Debug, Clone, Default)]
pub enum Backend {
    /// Media Foundation (system decoders; H.264 on the supported machines, no HEVC without the paid system extension).
    #[default]
    MediaFoundation,
    /// FFmpeg (LGPL shared build loaded from a folder; HEVC and H.264, D3D11VA hardware decode on the application's device).
    Ffmpeg(player_ffmpeg::FfmpegOptions),
}

/// Session options.
#[derive(Debug)]
pub struct OpenOptions {
    /// Decoder backend.
    pub backend: Backend,
    /// Start with the master muted (the pipeline runs, the device receives digital silence): the default for every automated check.
    pub start_muted: bool,
    /// Read the frame number from the test strip of synthetic media (test mode; costs a GPU read-back per frame).
    pub read_ids: bool,
    /// Preview size for the GPU scaler (`None` = source size).
    pub video_out: Option<(u32, u32)>,
    /// Produce RGBA frames for the window (false = BGRA/NV12 path of the PoC for headless checks).
    pub rgba: bool,
    /// Audio output.
    pub output: OutputChoice,
    /// Engine limits.
    pub engine: EngineCfg,
    /// Duration to use when the backend does not report one (100 ns).
    pub duration_hint: i64,
}

impl Default for OpenOptions {
    fn default() -> Self {
        Self {
            backend: Backend::MediaFoundation,
            start_muted: false,
            read_ids: false,
            video_out: None,
            rgba: false,
            output: OutputChoice::Default,
            engine: EngineCfg::default(),
            duration_hint: 0,
        }
    }
}

/// Bounded recorder of A/V skew samples (ms; frame time minus audio position).
#[derive(Debug, Default, Clone)]
pub struct SkewRecorder {
    n: u64,
    sum: f64,
    min: f64,
    max: f64,
    keep: Vec<f32>,
}

/// Summary of the recorded skew.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkewStats {
    /// Samples.
    pub n: u64,
    /// Mean (ms).
    pub mean_ms: f64,
    /// Smallest (ms).
    pub min_ms: f64,
    /// Largest (ms).
    pub max_ms: f64,
    /// 95th percentile of |skew| (ms).
    pub p95_abs_ms: f64,
}

const SKEW_KEEP: usize = 4096;

impl SkewRecorder {
    /// Adds a sample.
    pub fn add(&mut self, ms: f64) {
        if self.n == 0 {
            self.min = ms;
            self.max = ms;
        }
        self.n += 1;
        self.sum += ms;
        self.min = self.min.min(ms);
        self.max = self.max.max(ms);
        if self.keep.len() < SKEW_KEEP {
            self.keep.push(ms.abs() as f32);
        } else {
            // bounded: overwrite a rotating slot so that late samples are represented too
            let i = (self.n as usize) % SKEW_KEEP;
            self.keep[i] = ms.abs() as f32;
        }
    }

    /// Summary (zeros when empty).
    #[must_use]
    pub fn stats(&self) -> SkewStats {
        if self.n == 0 {
            return SkewStats {
                n: 0,
                mean_ms: 0.0,
                min_ms: 0.0,
                max_ms: 0.0,
                p95_abs_ms: 0.0,
            };
        }
        let mut v = self.keep.clone();
        v.sort_by(f32::total_cmp);
        let p95 = v[((v.len() - 1) as f64 * 0.95) as usize];
        SkewStats {
            n: self.n,
            mean_ms: self.sum / self.n as f64,
            min_ms: self.min,
            max_ms: self.max,
            p95_abs_ms: f64::from(p95),
        }
    }

    /// Forget everything (new measurement window).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// State for the UI and reports.
#[derive(Debug, Clone)]
pub struct SessionSnapshot {
    /// Engine snapshot (position, tracks, output, counters).
    pub engine: EngineSnapshot,
    /// Track metadata.
    pub tracks: Vec<TrackInfo>,
    /// Duration (100 ns).
    pub duration: i64,
    /// Source video size.
    pub src_size: (u32, u32),
    /// Video codec.
    pub codec: String,
    /// Frames presented.
    pub presented: u64,
    /// Frames dropped as late.
    pub dropped_late: u64,
    /// Frames of an older seek generation that were discarded.
    pub stale_frames: u64,
    /// Time of the last frame handed to the presenter (100 ns).
    pub last_frame_ts: Option<i64>,
    /// A/V skew at the presenter stage.
    pub av_skew: SkewStats,
    /// Times the video clock was re-anchored to the audio clock.
    pub reanchors: u64,
    /// Explanation of the track binding.
    pub binding_note: String,
    /// The audio device could not be opened; the reason (playback is silent).
    pub output_error: Option<String>,
    /// The clip ended.
    pub ended: bool,
}

/// What `Session::close` did.
#[derive(Debug, Clone)]
pub struct CloseReport {
    /// Audio engine threads.
    pub audio: ShutdownReport,
    /// The video decode thread was still blocked after its limit and was detached.
    pub video_detached: bool,
}

/// One open clip.
#[derive(Debug)]
pub struct Session {
    video: VideoPlayer,
    clock: SharedClock,
    engine: Engine,
    tracks: Vec<TrackInfo>,
    duration: i64,
    playing: bool,
    ended: bool,
    last_frame_ts: Option<i64>,
    skew: SkewRecorder,
    reanchors: u64,
    binding_note: String,
    output_error: Option<String>,
    video_eos: bool,
    pending_frame: bool,
    first_video_pts: Option<i64>,
    audio_start_offsets: Vec<Option<i64>>,
}

impl Session {
    /// Opens `path`: video presenter first (it decides whether the clip is playable at all), then the audio tracks, then the output.
    pub fn open(path: &str, gpu: &Gpu, opts: OpenOptions) -> Result<Self, String> {
        let clock = new_clock(0);
        let opts_backend_is_ffmpeg = matches!(opts.backend, Backend::Ffmpeg(_));
        let (video, audio) = match &opts.backend {
            Backend::MediaFoundation => (
                VideoPlayer::open_scaled(
                    path,
                    gpu,
                    true,
                    opts.read_ids,
                    clock.clone(),
                    opts.video_out,
                    opts.rgba,
                )?,
                open_audio_tracks(path)?,
            ),
            Backend::Ffmpeg(o) => open_ffmpeg(path, gpu, o, &opts, clock.clone())?,
        };
        let duration = if audio.duration > 0 {
            audio.duration
        } else {
            opts.duration_hint
        };
        // Task 021 (L-146): the 2.5 s step back before an exact seek is skipped only when EVERY sync sample of the AVC track is PROVEN to be an IDR start without
        // leading pictures (`edit_core::gop`, read from the samples themselves — not from `ctts` or the container's key-frame flag). Anything else keeps it.
        let (access_proof, exact_class) = if opts_backend_is_ffmpeg {
            (
                edit_core::gop::AccessProof::NotProven(edit_core::gop::NotProven::NotMp4),
                edit_core::gop::ExactSeekClass::Standard,
            )
        } else {
            edit_core::gop::access_report(
                Path::new(path),
                &std::sync::atomic::AtomicBool::new(false),
            )
        };
        if access_proof.is_proven() {
            video.set_closed_gop(true);
        }
        // Task 022 (L-150): Media Foundation does not honour recovery points (gradual refresh) after a seek; such streams get bounded sequential exact seeks
        video.set_exact_class(exact_class);
        let infos: Vec<TrackInfo> = audio.slots.iter().map(|s| s.info.clone()).collect();
        let playable = audio.slots.iter().any(|s| s.source.is_ok());
        let mut output_error = None;
        let output: Box<dyn AudioOutput> = match (opts.output, playable) {
            (OutputChoice::Silent, _) | (_, false) => Box::new(SilentOutput::new()),
            (OutputChoice::Custom(o), true) => o,
            (choice, true) => {
                let id = match &choice {
                    OutputChoice::Endpoint(id) => Some(id.as_str()),
                    _ => None,
                };
                match WasapiOutput::open(id) {
                    Ok(o) => Box::new(o),
                    Err(e) => {
                        output_error = Some(e);
                        Box::new(SilentOutput::new())
                    }
                }
            }
        };
        let cfg = EngineCfg {
            duration,
            ..opts.engine.clone()
        };
        let engine = Engine::start(audio.slots, output, 0, cfg)?;
        engine.set_master_muted(opts.start_muted);
        let mut s = Self {
            video,
            clock,
            engine,
            tracks: infos,
            duration,
            playing: false,
            ended: false,
            last_frame_ts: None,
            skew: SkewRecorder::default(),
            reanchors: 0,
            binding_note: audio.binding_note,
            audio_start_offsets: audio.start_offsets,
            output_error,
            video_eos: false,
            pending_frame: true,
            first_video_pts: None,
        };
        s.video.seek(0, true);
        s.pending_frame = true;
        if opts_backend_is_ffmpeg {
            s.wait_first_frame(FIRST_FRAME_WAIT);
        }
        Ok(s)
    }

    /// Pumps until the first frame of the clip has been presented (or `limit` has passed): the cold start of a hardware decoder (device, surface pool,
    /// reorder delay) is paid inside `open` instead of as skipped picture when playback starts right after opening. The wait is bounded; a clip whose
    /// first frame does not arrive in time still opens (the player then behaves as before).
    fn wait_first_frame(&mut self, limit: Duration) {
        let t0 = Instant::now();
        while t0.elapsed() < limit {
            match self.pump(Duration::from_millis(4), false) {
                Ok(VideoEvent::Presented { .. } | VideoEvent::EndOfStream) | Err(_) => break,
                Ok(_) => {}
            }
        }
    }

    fn eng(&self) -> &Engine {
        &self.engine
    }

    /// Timeline facts an editor needs (source timeline, 100 ns): duration, PTS of the first video frame (`None` until it was presented), the nominal
    /// frame period is not reported (VFR clips have none) and every audio track with its stable id (`id:<container id>`, or `ordinal:<n>` when the
    /// container states none) and its start offset (`None`: this backend did not report it; see [`OpenedAudio::start_offsets`]; never a guessed 0).
    #[must_use]
    pub fn timeline(&self) -> player::ClipTimeline {
        player::ClipTimeline {
            duration: self.duration,
            first_video_pts: self.first_video_pts,
            nominal_frame_period: None,
            audio: self
                .tracks
                .iter()
                .map(|t| player::AudioTrackTime {
                    id: if t.container_track_id > 0 {
                        format!("id:{}", t.container_track_id)
                    } else {
                        format!("ordinal:{}", t.ordinal)
                    },
                    start_offset: self.audio_start_offsets.get(t.ordinal).copied().flatten(),
                })
                .collect(),
        }
    }

    /// See `VideoPlayer::set_closed_gop`: the caller has PROVEN that every key frame is a clean start, so exact seeks need no preroll.
    pub fn set_closed_gop(&self, closed: bool) {
        self.video.set_closed_gop(closed);
    }

    /// Task 022 (L-150): see `VideoPlayer::set_exact_class`.
    pub fn set_exact_class(&self, class: edit_core::gop::ExactSeekClass) {
        self.video.set_exact_class(class);
    }

    /// Supplies the start offsets (100 ns, by track ordinal) of the audio tracks when the backend does not report them. Offsets that are already
    /// reported are kept unless `overwrite` is true.
    pub fn set_audio_start_offsets(&mut self, offsets: &[Option<i64>], overwrite: bool) {
        if self.audio_start_offsets.len() < offsets.len() {
            self.audio_start_offsets.resize(offsets.len(), None);
        }
        for (i, o) in offsets.iter().enumerate() {
            if overwrite || self.audio_start_offsets[i].is_none() {
                self.audio_start_offsets[i] = *o;
            }
        }
    }

    /// Track metadata.
    #[must_use]
    pub fn tracks(&self) -> &[TrackInfo] {
        &self.tracks
    }

    /// Duration (100 ns).
    #[must_use]
    pub fn duration(&self) -> i64 {
        self.duration
    }

    /// Starts or resumes playback (from the start after the end).
    pub fn play(&mut self) {
        if self.ended {
            self.ended = false;
            self.video_eos = false;
            self.video.seek(0, true);
            self.pending_frame = true;
        }
        self.eng().play();
        if let Ok(mut c) = self.clock.lock() {
            let pos = self.eng().position();
            c.seek(pos, Instant::now());
            c.resume(Instant::now());
        }
        self.playing = true;
    }

    /// Pauses (position kept).
    pub fn pause(&mut self) {
        self.eng().pause();
        if let Ok(mut c) = self.clock.lock() {
            c.pause(Instant::now());
        }
        self.playing = false;
    }

    /// Stops: pause and return to the start (the first frame is shown).
    pub fn stop(&mut self) {
        self.pause();
        self.seek(0, true);
        self.ended = false;
    }

    /// Legacy seek (clamped to `duration - 100 ms`). `accurate` = `SeekMode::ExactAtOrAfter`, otherwise `SeekMode::Fast`.
    pub fn seek(&mut self, t: i64, accurate: bool) {
        let max = (self.duration - HNS_PER_S / 10).max(0);
        let t = t.clamp(0, if self.duration > 0 { max } else { i64::MAX });
        self.seek_mode(
            t,
            if accurate {
                SeekMode::ExactAtOrAfter
            } else {
                SeekMode::Fast
            },
        );
    }

    /// Seeks with explicit semantics (see `player::seek`). The audio engine is repositioned to the same target; the video side delivers the frame the
    /// mode defines and never an earlier one in disguise. [`Session::seek_report`] tells what was delivered.
    pub fn seek_mode(&mut self, t: i64, mode: SeekMode) {
        // Unlike the legacy `seek` there is no 100 ms safety margin at the end: a target after the last frame must be answered honestly
        // (`SeekOutcome::NoFrameAtOrAfter`), not by a frame that is earlier than the target.
        let t = t.clamp(
            0,
            if self.duration > 0 {
                self.duration
            } else {
                i64::MAX
            },
        );
        self.eng().seek(t);
        self.video.seek_mode(t, mode);
        self.pending_frame = true;
        self.ended = false;
        self.video_eos = false;
        self.last_frame_ts = None;
    }

    /// (frames the decoder delivered as GPU textures, frames delivered in system memory) so far: the evidence of hardware decoding.
    pub fn decoder_frames(&self) -> (u64, u64) {
        self.video.decoder_frames()
    }

    /// Report of the newest seek (`None` until its frame, or its end, has been produced by the decode thread).
    pub fn seek_report(&self) -> Option<SeekReport> {
        self.video.seek_report()
    }

    /// Sets the gain of audio track `i` (linear).
    pub fn set_track_gain(&self, i: usize, g: f32) {
        self.eng().set_gain(i, g);
    }

    /// Mutes or unmutes audio track `i`.
    pub fn set_track_muted(&self, i: usize, m: bool) {
        self.eng().set_muted(i, m);
    }

    /// Master gain (linear).
    pub fn set_master_gain(&self, g: f32) {
        self.eng().set_master_gain(g);
    }

    /// Master mute.
    pub fn set_master_muted(&self, m: bool) {
        self.eng().set_master_muted(m);
    }

    /// Audio-master position (100 ns).
    #[must_use]
    pub fn position(&self) -> i64 {
        self.eng().position()
    }

    /// Whether playback is running.
    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// True while the owner thread has something to drive: playing, or a frame is owed after opening / seeking.
    #[must_use]
    pub fn wants_pump(&self) -> bool {
        self.playing || self.pending_frame
    }

    /// Re-anchors the video clock to the audio position while playing.
    fn discipline(&mut self) {
        if !self.playing {
            return;
        }
        let now = Instant::now();
        let pos = self.eng().position();
        if let Ok(mut c) = self.clock.lock() {
            let cur = c.media_at(now);
            if (cur - pos).abs() > REANCHOR_MS * HNS_PER_S / 1000 {
                c.seek(pos, now);
                self.reanchors += 1;
            }
        }
    }

    /// Drives the session once: disciplines the video clock, presents at most one frame (waiting up to `timeout` for it), checks the engine.
    /// Call it in a loop from the thread that owns the session. `paced` = frames wait for their due time.
    pub fn pump(&mut self, timeout: Duration, paced: bool) -> Result<VideoEvent, String> {
        self.discipline();
        if !self.playing && !self.pending_frame {
            // Paused (or ended) and no frame owed to the user: do not touch the decoder. Without this gate the presenter would run unpaced
            // ahead of the audio while paused (found in PLY-02: 246 frames during a 0.5 s pause).
            std::thread::sleep(timeout.min(Duration::from_millis(5)));
            self.pump_engine_events();
            return Ok(VideoEvent::Idle);
        }
        let ev = self.video.step(timeout, paced)?;
        match ev {
            VideoEvent::Presented { ts, .. } => {
                self.pending_frame = false;
                self.last_frame_ts = Some(ts);
                // the open-time seek is "first frame at or after 0": the first frame ever presented is the first frame of the clip
                self.first_video_pts.get_or_insert(ts);
                if self.playing && !self.ended {
                    let pos = self.eng().position();
                    self.skew.add((ts - pos) as f64 / 1e4);
                }
            }
            VideoEvent::EndOfStream => self.video_eos = true,
            _ => {}
        }
        self.pump_engine_events();
        if self.video_eos && self.duration == 0 && self.playing {
            self.finish();
        }
        Ok(ev)
    }

    fn pump_engine_events(&mut self) {
        for e in self.eng().poll_events() {
            if e == Event::Ended {
                self.finish();
            }
        }
    }

    fn finish(&mut self) {
        self.ended = true;
        self.playing = false;
        self.eng().pause();
        if let Ok(mut c) = self.clock.lock() {
            c.pause(Instant::now());
        }
    }

    /// Takes the last converted frame as RGBA (window path) into `buf`.
    pub fn read_back(&mut self, buf: &mut Vec<u8>) -> Result<(u32, u32), String> {
        self.video.read_back(buf)
    }

    /// Starts a new A/V measurement window.
    pub fn reset_skew(&mut self) {
        self.skew.reset();
    }

    /// Snapshot.
    #[must_use]
    pub fn snapshot(&self) -> SessionSnapshot {
        let mut engine = self.eng().snapshot();
        if self.ended {
            engine.state = EngineState::Ended;
        }
        SessionSnapshot {
            engine,
            tracks: self.tracks.clone(),
            duration: self.duration,
            src_size: self.video.size,
            codec: self.video.codec.clone(),
            presented: self.video.stats.presented,
            dropped_late: self.video.stats.dropped_late,
            stale_frames: self.video.stats.stale,
            last_frame_ts: self.last_frame_ts,
            av_skew: self.skew.stats(),
            reanchors: self.reanchors,
            binding_note: self.binding_note.clone(),
            output_error: self.output_error.clone(),
            ended: self.ended,
        }
    }

    /// Statuses of the tracks (convenience for the UI).
    #[must_use]
    pub fn track_status(&self) -> Vec<TrackStatus> {
        self.eng()
            .snapshot()
            .tracks
            .into_iter()
            .map(|t| t.status)
            .collect()
    }

    /// Closes with bounded waits; the report says whether anything had to be detached.
    pub fn close(self, timeout: Duration) -> CloseReport {
        let before = DETACHED_VIDEO_THREADS.load(Ordering::SeqCst);
        let Session {
            mut video, engine, ..
        } = self;
        let audio = engine.shutdown(timeout);
        video.close();
        CloseReport {
            audio,
            video_detached: DETACHED_VIDEO_THREADS.load(Ordering::SeqCst) > before,
        }
    }
}
