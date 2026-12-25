//! The real Instant Replay backend (Task 049, ADR 0077): the adapter between the controller of Task 048 (`ReplayBackend`) and the engine
//! (`replay-engine`: a supervised FFmpeg session writing closed fragments, the `replay-buffer` model, verified clip publication).
//!
//! Nothing here chooses a source: the media provider is INJECTED by whoever builds the backend (`ProviderFactory`). In the product the injection point does
//! not exist while `INSTANT_REPLAY_RELEASED` is `false`: the panel is built with the not-released backend. The non-distributed integration target builds this
//! backend with a controlled provider (Task 051); there is no command line flag, no environment variable and no setting that does it.
//!
//! Blocking work (starting FFmpeg, ending a session) runs on its own thread; `tick` collects the results, so the user interface never waits for it.

#![allow(
    dead_code,
    reason = "built and used only by the non-distributed integration target and by tests while INSTANT_REPLAY_RELEASED is false"
)]

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use replay_engine::{
    Engine, EngineConfig, EngineError, EngineState, MediaProvider, SaveHandle, StopReport,
};

use crate::replay_model::{
    AudioSource, AudioState, LengthProblem, RECENT_SAVES_MAX, Refusal, ReplayBackend, ReplayState,
    ReplayStatus, SaveAccepted, SaveEntry, SaveReport, SaveResult, Unavailable, buffer_limit_bytes,
    validate_history_s,
};

/// Builds the provider of a new session when the user switches Instant Replay on. `Err(Refusal::NoSource)` when no source is chosen: the backend never
/// picks one.
pub type ProviderFactory = Box<dyn FnMut() -> Result<Box<dyn MediaProvider>, Refusal> + Send>;

/// Everything the backend needs besides the provider.
#[derive(Debug, Clone)]
pub struct EngineSettings {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    /// The private buffer root: outside every library root.
    pub buffer_root: PathBuf,
    /// Where finished clips are published (a library folder).
    pub clips_dir: PathBuf,
    pub library_roots: Vec<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub tracks: Vec<String>,
    pub video_kbps: u32,
    pub call_log: Option<PathBuf>,
}

enum Phase {
    Off,
    Starting(JoinHandle<Result<Engine, EngineError>>),
    On(Engine),
    Stopping(JoinHandle<StopReport>),
}

impl std::fmt::Debug for Phase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Phase::Off => "Off",
            Phase::Starting(_) => "Starting",
            Phase::On(_) => "On",
            Phase::Stopping(_) => "Stopping",
        })
    }
}

pub struct EngineBackend {
    settings: EngineSettings,
    factory: ProviderFactory,
    phase: Phase,
    history_s: u32,
    running: Vec<(SaveHandle, u64)>,
    last_save: Option<SaveReport>,
    /// When (session axis, microseconds) the save in `last_save` finished: a later-collected result that finished earlier never replaces it.
    last_finish_us: u64,
    recent: Vec<SaveEntry>,
    fault: Option<&'static str>,
    source_label: Option<String>,
}

impl std::fmt::Debug for EngineBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineBackend")
            .field("phase", &self.phase)
            .field("history_s", &self.history_s)
            .field("running_saves", &self.running.len())
            .finish()
    }
}

fn static_fault(code: &str) -> &'static str {
    if code.starts_with("encoder-exited") {
        "encoder-exited"
    } else if code.starts_with("encoder-stalled") {
        "encoder-stalled"
    } else if code.starts_with("encoder-pipe") {
        "encoder-pipe-closed"
    } else if code.starts_with("provider") {
        "provider-fault"
    } else {
        "engine-fault"
    }
}

fn static_failure(code: &str) -> &'static str {
    match code {
        "export-quota" => "export-quota",
        "cancelled-by-stop" => "cancelled-by-stop",
        c if c.starts_with("verify") => "verify-failed",
        c if c.starts_with("remux") => "remux-failed",
        c if c.starts_with("publish") => "publish-failed",
        c if c.starts_with("fragment") => "fragment-unavailable",
        _ => "export-failed",
    }
}

impl EngineBackend {
    #[must_use]
    pub fn new(settings: EngineSettings, factory: ProviderFactory, history_s: u32) -> Self {
        Self {
            settings,
            factory,
            phase: Phase::Off,
            history_s,
            running: Vec::new(),
            last_save: None,
            last_finish_us: 0,
            recent: Vec::new(),
            fault: None,
            source_label: None,
        }
    }

    /// The label shown for the chosen source (set by whoever builds the provider; never logged).
    pub fn set_source_label(&mut self, label: impl Into<String>) {
        self.source_label = Some(label.into());
    }

    fn engine_config(&self) -> EngineConfig {
        let s = &self.settings;
        EngineConfig {
            ffmpeg: s.ffmpeg.clone(),
            ffprobe: s.ffprobe.clone(),
            root: s.buffer_root.clone(),
            library_roots: s.library_roots.clone(),
            width: s.width,
            height: s.height,
            fps: s.fps,
            tracks: s.tracks.clone(),
            video_kbps: s.video_kbps,
            encoder: replay_engine::EncoderKind::Nvenc,
            fragment_seconds: 1,
            history: Duration::from_secs(u64::from(self.history_s)),
            max_bytes: buffer_limit_bytes(self.history_s, s.tracks.len() as u32),
            max_segments: (self.history_s as usize + 130).max(150),
            max_saves: 4,
            tail_wait: Duration::from_secs(6),
            export_budget_bytes: 4 * 1024 * 1024 * 1024,
            call_log: s.call_log.clone(),
            keep_buffer: false,
            verify_encoder: true,
            strategy: replay_engine::ExportStrategy::Exact,
        }
    }

    /// Collects EVERY finished save of this tick (several can finish between two ticks, in any order). Each accepted command ends in exactly one entry
    /// of `recent`; `last_save` is the one that finished last by its own clock, whatever the order of collection.
    fn collect_saves(&mut self) {
        let mut still = Vec::new();
        let mut finished: Vec<(u64, SaveEntry)> = Vec::new();
        for (h, requested_ms) in std::mem::take(&mut self.running) {
            match h.try_report() {
                None => still.push((h, requested_ms)),
                Some(r) => {
                    let actual_ms = r.clip_to_us.saturating_sub(r.clip_from_us) / 1000;
                    let outcome = match (&r.failure, r.path.is_some()) {
                        (None, true) => SaveResult::Completed {
                            complete: r.complete,
                        },
                        (Some(code), _) if code == "cancelled-by-stop" => SaveResult::Cancelled,
                        (Some(code), _) => SaveResult::Failed(static_failure(code)),
                        (None, false) => SaveResult::Failed("export-failed"),
                    };
                    let finish_us = r.t_us.saturating_add(r.ready_ms.saturating_mul(1000));
                    finished.push((
                        finish_us,
                        SaveEntry {
                            id: h.id.0,
                            report: SaveReport {
                                requested_ms,
                                actual_ms,
                                outcome,
                            },
                        },
                    ));
                }
            }
        }
        self.running = still;
        finished.sort_by_key(|(t, e)| (*t, e.id));
        for (finish_us, entry) in finished {
            if self.recent.len() == RECENT_SAVES_MAX {
                self.recent.remove(0);
            }
            self.recent.push(entry);
            if finish_us >= self.last_finish_us {
                self.last_finish_us = finish_us;
                self.last_save = Some(entry.report);
            }
        }
    }
}
impl ReplayBackend for EngineBackend {
    fn status(&self) -> ReplayStatus {
        let mut st = ReplayStatus::disabled(self.history_s, None);
        st.last_save = self.last_save;
        st.recent_saves.clone_from(&self.recent);
        st.source.clone_from(&self.source_label);
        let tracks = &self.settings.tracks;
        let audio = |state| {
            tracks
                .iter()
                .map(|t| AudioSource {
                    label: t.clone(),
                    state,
                })
                .collect::<Vec<_>>()
        };
        match &self.phase {
            Phase::Off => {
                if let Some(code) = self.fault {
                    st.state = ReplayState::Error;
                    st.unavailable = Some(Unavailable::Fault(code));
                }
            }
            Phase::Starting(_) => st.state = ReplayState::Preparing,
            Phase::Stopping(_) => st.state = ReplayState::Stopping,
            Phase::On(e) => {
                let s = e.stats();
                st.available_ms = s.available_history_us / 1000;
                st.buffer_bytes = s.bytes;
                st.buffer_limit_bytes = buffer_limit_bytes(self.history_s, tracks.len() as u32);
                // the number of ACCEPTED commands without a result (the buffer's pin count is not that: one save may hold more than one pin)
                st.saves_running = u32::try_from(self.running.len()).unwrap_or(u32::MAX);
                match e.state() {
                    EngineState::Running | EngineState::Starting => {
                        st.audio = audio(AudioState::Active);
                        st.state = if !self.running.is_empty() {
                            ReplayState::SavingClip
                        } else if s.available_history_us == 0 {
                            ReplayState::Buffering
                        } else {
                            ReplayState::HistoryAvailable
                        };
                    }
                    EngineState::SourceLost(_) => {
                        st.audio = audio(AudioState::Lost);
                        st.state = ReplayState::SourceLost;
                        st.unavailable = Some(Unavailable::SourceLost);
                    }
                    EngineState::Fault(code) => {
                        st.state = ReplayState::Error;
                        st.unavailable = Some(Unavailable::Fault(static_fault(&code)));
                    }
                    EngineState::Stopping | EngineState::Stopped => {
                        st.state = ReplayState::Stopping
                    }
                }
            }
        }
        st
    }

    fn enable(&mut self) -> Result<(), Refusal> {
        match self.phase {
            Phase::Starting(_) => return Err(Refusal::Preparing),
            Phase::Stopping(_) => return Err(Refusal::Stopping),
            Phase::On(_) => return Ok(()),
            Phase::Off => {}
        }
        let provider = (self.factory)()?;
        self.fault = None;
        let cfg = self.engine_config();
        self.phase = Phase::Starting(
            std::thread::Builder::new()
                .name("mf-replay-start".into())
                .spawn(move || Engine::start(cfg, provider))
                .map_err(|_| Refusal::Error)?,
        );
        Ok(())
    }

    fn disable(&mut self) {
        if let Phase::On(e) = std::mem::replace(&mut self.phase, Phase::Off) {
            // a running save is finished first (bounded), then the session ends; the user interface never waits for it
            match std::thread::Builder::new()
                .name("mf-replay-stop".into())
                .spawn(move || e.stop(Duration::from_secs(60)))
            {
                Ok(h) => self.phase = Phase::Stopping(h),
                Err(_) => self.fault = Some("engine-fault"),
            }
            // (if the thread could not be started the engine was moved into the closure and is dropped there; the Job Object ends the encoder)
        }
    }

    fn save_last(&mut self, secs: u32, accepted_at: Instant) -> Result<SaveAccepted, Refusal> {
        let Phase::On(e) = &self.phase else {
            return Err(match self.phase {
                Phase::Starting(_) => Refusal::Preparing,
                Phase::Stopping(_) => Refusal::Stopping,
                _ => Refusal::NotEnabled,
            });
        };
        let available_ms = e.stats().available_history_us / 1000;
        let h = e
            .request_save(
                accepted_at,
                Duration::from_secs(u64::from(secs)),
                &self.settings.clips_dir,
            )
            .map_err(|err| match err {
                EngineError::NotRunning => Refusal::Error,
                EngineError::Save(m) if m.contains("saves") => Refusal::TooManySaves,
                EngineError::Save(m) if m.contains("InvalidLength") => Refusal::InvalidLength,
                _ => Refusal::Error,
            })?;
        let requested_ms = u64::from(secs) * 1000;
        self.running.push((h, requested_ms));
        Ok(SaveAccepted {
            requested_ms,
            available_ms,
        })
    }

    fn set_history_s(&mut self, secs: u32) -> Result<(), LengthProblem> {
        validate_history_s(secs, self.settings.tracks.len() as u32, None)?;
        if let Phase::On(e) = &self.phase {
            e.set_history(Duration::from_secs(u64::from(secs)))
                .map_err(|_| LengthProblem::TooShort)?;
        }
        self.history_s = secs;
        Ok(())
    }

    fn tick(&mut self, _elapsed: Duration) {
        self.collect_saves();
        let phase = std::mem::replace(&mut self.phase, Phase::Off);
        self.phase = match phase {
            Phase::Starting(h) if h.is_finished() => match h.join() {
                Ok(Ok(e)) => Phase::On(e),
                Ok(Err(err)) => {
                    self.fault = Some(match err {
                        EngineError::EncoderUnavailable(_) => "encoder-unavailable",
                        EngineError::RootInsideLibrary(_) => "buffer-inside-library",
                        _ => "engine-start-failed",
                    });
                    Phase::Off
                }
                Err(_) => {
                    self.fault = Some("engine-start-failed");
                    Phase::Off
                }
            },
            Phase::Stopping(h) if h.is_finished() => {
                let _ = h.join();
                Phase::Off
            }
            other => other,
        };
    }

    fn folder_conflict(&self, folder: &Path) -> bool {
        match &self.phase {
            Phase::On(e) => e.check_library_folder(folder).is_err(),
            _ => replay_engine::guard::overlaps(&self.settings.buffer_root, folder),
        }
    }
}

impl Drop for EngineBackend {
    fn drop(&mut self) {
        // the application is closing: end the session (the encoder never outlives it; the Job Object is the last line of defence)
        match std::mem::replace(&mut self.phase, Phase::Off) {
            Phase::On(e) => {
                let _ = e.stop(Duration::from_secs(5));
            }
            // a session that is still starting is finished and stopped, never abandoned
            Phase::Starting(h) => {
                if let Ok(Ok(e)) = h.join() {
                    let _ = e.stop(Duration::from_secs(5));
                }
            }
            Phase::Stopping(h) => {
                let _ = h.join();
            }
            Phase::Off => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay_model::{Origin, Outcome, ReplayCommand, ReplayController, ReplaySettings};
    use replay_engine::synth::SynthProvider;

    fn bin() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tools")
            .join("ffmpeg-lgpl")
            .join("n8.1")
            .join("ffmpeg-n8.1-latest-win64-lgpl-shared-8.1")
            .join("bin")
    }

    fn work(tag: &str) -> PathBuf {
        crate::test_evidence::fresh_dir(&format!("app-{tag}"))
    }

    fn wait_for(
        c: &mut ReplayController,
        secs: u64,
        mut ok: impl FnMut(&ReplayStatus) -> bool,
    ) -> ReplayStatus {
        let until = Instant::now() + Duration::from_secs(secs);
        loop {
            c.tick(Duration::from_millis(100));
            let st = c.status();
            if ok(&st) || Instant::now() > until {
                return st;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The real backend behind the real controller: enable -> buffering -> history -> save (button) -> a finished clip in the library folder -> disable.
    /// Real FFmpeg and NVENC, a small synthetic picture; `scripts/test-replay-engine.ps1`.
    #[test]
    #[ignore = "real FFmpeg/NVENC for ~45 s; scripts/test-replay-engine.ps1"]
    fn the_controller_drives_the_real_engine_from_the_button_to_a_finished_clip() {
        let w = work("button");
        let library = w.join("Library");
        let clips = library.join("Clips");
        std::fs::create_dir_all(&clips).expect("clips");
        let settings = EngineSettings {
            ffmpeg: bin().join("ffmpeg.exe"),
            ffprobe: bin().join("ffprobe.exe"),
            buffer_root: w.join("buffer"),
            clips_dir: clips.clone(),
            library_roots: vec![library.clone()],
            width: 640,
            height: 360,
            fps: 60,
            tracks: vec!["game".into(), "messenger".into(), "microphone".into()],
            video_kbps: 4000,
            call_log: Some(w.join("calls.log")),
        };
        let factory: ProviderFactory = Box::new(|| {
            let (p, _ctl) = SynthProvider::new(
                640,
                360,
                60,
                3,
                Some(60 * 40),
                Duration::from_millis(1200),
                5,
            );
            Ok(Box::new(p) as Box<dyn MediaProvider>)
        });
        let backend = EngineBackend::new(settings, factory, 30);
        let mut c = ReplayController::new(Box::new(backend), ReplaySettings::default());
        assert_eq!(c.status().state, ReplayState::Disabled);
        // no material while it is off: refused, nothing is created
        let now = Instant::now();
        assert_eq!(
            c.command(ReplayCommand::SaveLast(15), Origin::Button, now),
            Outcome::Refused(Refusal::NotEnabled)
        );
        assert_eq!(
            c.command(ReplayCommand::Enable, Origin::Button, now),
            Outcome::Enabled
        );
        let st = wait_for(&mut c, 20, |s| {
            s.state == ReplayState::Buffering || s.state == ReplayState::HistoryAvailable
        });
        assert!(st.state.capturing(), "{:?}", st.state);
        // the folder conflict (L-324) is answered while the session runs
        assert!(c.folder_conflict(&w.join("buffer")));
        assert!(!c.folder_conflict(&w.join("elsewhere")));
        let st = wait_for(&mut c, 40, |s| s.available_ms >= 20_000);
        assert!(st.available_ms >= 20_000, "{st:?}");
        let accepted = Instant::now();
        let out = c.command(ReplayCommand::SaveLast(15), Origin::Button, accepted);
        assert!(
            matches!(
                out,
                Outcome::SaveAccepted {
                    requested_ms: 15_000,
                    ..
                }
            ),
            "{out:?}"
        );
        let st = wait_for(&mut c, 60, |s| s.last_save.is_some());
        let last = st.last_save.expect("a save result");
        assert!(
            matches!(last.outcome, SaveResult::Completed { .. }),
            "{last:?}"
        );
        let names: Vec<String> = std::fs::read_dir(&clips)
            .expect("clips")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(
            names.len(),
            1,
            "one finished clip and nothing technical: {names:?}"
        );
        assert!(
            names[0].ends_with(".mp4") && !names[0].contains(".part"),
            "{names:?}"
        );
        // capture goes on after the save
        let st = c.status();
        assert!(st.state.capturing(), "{:?}", st.state);
        assert_eq!(
            c.command(ReplayCommand::Disable, Origin::Button, Instant::now()),
            Outcome::Disabling
        );
        let st = wait_for(&mut c, 60, |s| s.state == ReplayState::Disabled);
        assert_eq!(st.state, ReplayState::Disabled);
        let leftover: Vec<_> = std::fs::read_dir(w.join("buffer"))
            .map(|r| r.flatten().map(|e| e.file_name()).collect())
            .unwrap_or_default();
        assert!(
            leftover.is_empty(),
            "the private buffer is gone: {leftover:?}"
        );
    }

    fn small_settings(w: &Path) -> (EngineSettings, PathBuf) {
        let library = w.join("Library");
        let clips = library.join("Clips");
        std::fs::create_dir_all(&clips).expect("clips");
        (
            EngineSettings {
                ffmpeg: crate::test_evidence::gated_bins(&crate::test_evidence::task(), &bin()).0,
                ffprobe: crate::test_evidence::gated_bins(&crate::test_evidence::task(), &bin()).1,
                buffer_root: w.join("buffer"),
                clips_dir: clips.clone(),
                library_roots: vec![library],
                width: 640,
                height: 360,
                fps: 60,
                tracks: vec!["game".into(), "messenger".into(), "microphone".into()],
                video_kbps: 4000,
                call_log: Some(w.join("calls.log")),
            },
            clips,
        )
    }

    /// Task 053: several accepted saves, finishing in any order, the section's list and the excess command. Every accepted command ends in exactly ONE
    /// entry (a clip, a failure or a cancellation), the list stays bounded, `last_save` is one of the entries, the command beyond the limit is refused and
    /// never appears in the list, and a Stop leaves no running save behind.
    #[test]
    #[ignore = "real FFmpeg/NVENC for ~90 s; scripts/test-replay-engine.ps1"]
    fn every_accepted_save_ends_in_exactly_one_result_whatever_the_order_and_a_stop_cancels_the_rest()
     {
        let w = work("many-saves");
        let (settings, clips) = small_settings(&w);
        let factory: ProviderFactory = Box::new(|| {
            let (p, _ctl) = SynthProvider::new(
                640,
                360,
                60,
                3,
                Some(60 * 90),
                Duration::from_millis(1200),
                5,
            );
            Ok(Box::new(p.with_session(9)) as Box<dyn MediaProvider>)
        });
        let mut b = EngineBackend::new(settings, factory, 40);
        b.enable().expect("enable");
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            b.tick(Duration::from_millis(100));
            if b.status().available_ms >= 32_000 || Instant::now() > until {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(b.status().available_ms >= 30_000, "{:?}", b.status());
        // four saves at once: long ones first, a very short one last (it normally finishes first), then one more than the engine allows
        let lens = [30u32, 20, 25, 2];
        for (i, len) in lens.iter().enumerate() {
            let a = b
                .save_last(*len, Instant::now())
                .unwrap_or_else(|e| panic!("save {i}: {e:?}"));
            assert_eq!(a.requested_ms, u64::from(*len) * 1000);
        }
        assert_eq!(
            b.save_last(5, Instant::now()).unwrap_err(),
            Refusal::TooManySaves,
            "the fifth command is refused"
        );
        assert_eq!(b.status().saves_running, 4);
        // wait until the first result exists, then stop with the others possibly still running: they are cancelled, not lost
        let until = Instant::now() + Duration::from_secs(120);
        while b.status().recent_saves.is_empty() && Instant::now() < until {
            b.tick(Duration::from_millis(100));
            std::thread::sleep(Duration::from_millis(50));
        }
        b.disable();
        let until = Instant::now() + Duration::from_secs(120);
        loop {
            b.tick(Duration::from_millis(100));
            let st = b.status();
            if (st.recent_saves.len() == lens.len() && st.saves_running == 0)
                || Instant::now() > until
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let st = b.status();
        println!("RESULTS {:?}", st.recent_saves);
        assert_eq!(
            st.recent_saves.len(),
            lens.len(),
            "one result per accepted command: {:?}",
            st.recent_saves
        );
        let mut ids: Vec<u64> = st.recent_saves.iter().map(|e| e.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), lens.len(), "every id exactly once");
        assert!(st.recent_saves.len() <= RECENT_SAVES_MAX);
        let clips_made = std::fs::read_dir(&clips)
            .expect("clips")
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".mp4"))
            .count();
        let all_names = std::fs::read_dir(&clips).expect("clips").flatten().count();
        let completed = st
            .recent_saves
            .iter()
            .filter(|e| matches!(e.report.outcome, SaveResult::Completed { .. }))
            .count();
        let cancelled = st
            .recent_saves
            .iter()
            .filter(|e| matches!(e.report.outcome, SaveResult::Cancelled))
            .count();
        assert_eq!(
            clips_made, completed,
            "a Completed entry is a finished file"
        );
        assert_eq!(
            all_names, clips_made,
            "nothing technical or unfinished is in the library folder"
        );
        assert!(completed >= 1, "at least one clip finished");
        assert!(
            st.last_save
                .is_some_and(|l| st.recent_saves.iter().any(|e| e.report == l)),
            "last_save is one of the entries"
        );
        println!(
            "RESULT completed={completed} cancelled={cancelled} failed={}",
            st.recent_saves.len() - completed - cancelled
        );
    }

    #[test]
    fn the_failure_codes_of_the_engine_are_mapped_to_stable_words() {
        assert_eq!(static_failure("export-quota"), "export-quota");
        assert_eq!(static_failure("cancelled-by-stop"), "cancelled-by-stop");
        assert_eq!(static_failure("verify-codec"), "verify-failed");
        assert_eq!(static_failure("remux-x"), "remux-failed");
        assert_eq!(static_failure("publish-name"), "publish-failed");
        assert_eq!(static_failure("fragment-corrupt"), "fragment-unavailable");
        assert_eq!(static_failure("anything else"), "export-failed");
    }
}
