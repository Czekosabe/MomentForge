//! Instant Replay state model and the one command contract of the buttons and the hotkeys (Task 048, ADR 0076; REQ-REP-07..16).
//!
//! * [`ReplayState`] is the user-visible state of Instant Replay (nine states); [`ReplayStatus`] is one snapshot of everything the section shows.
//! * [`ReplayBackend`] is what a capture pipeline has to offer. The production backend is [`NotReleasedBackend`]: Instant Replay is not released
//!   (`INSTANT_REPLAY_RELEASED = false`), so it only reports "unavailable" and refuses every command with that reason. A controlled synthetic
//!   backend exists in the tests only (`replay_synth`); no part of this module pretends a working feature.
//! * [`ReplayController`] is the single place where a command is decided. The buttons and the hotkeys call the same function ([`ReplayController::command`]):
//!   same checks, same refusals; a hotkey additionally gets the burst protection. A command never selects a source, never produces an empty clip and
//!   never guesses a length.
//! * [`ReplaySettings`] (history length, length of "Save last X") is kept in `replay.txt`; capture itself is never persisted as "on" (it is OFF at every
//!   start, auto-start is not offered in this version).
//! * The limits offered to the user come from the capabilities (`MIN_HISTORY_S`..`MAX_HISTORY_S`, the free space of the buffer disk), not from a
//!   fixed list alone.

#![forbid(unsafe_code)]

use std::path::Path;
use std::time::{Duration, Instant};

use localization::Msg;

use crate::recorder_ui::HOTKEY_MIN_INTERVAL;

/// Instant Replay is not released to users in this version: the production backend is unavailable and the replay hotkeys are never registered.
/// Flipping this constant is a separate decision (it needs the production pipeline, the real 8 h test and the owner's defaults).
pub const INSTANT_REPLAY_RELEASED: bool = false;

/// The shortest history / clip the product offers (the model accepts the same minimum: `replay_buffer::Limits::MIN_HISTORY`).
pub const MIN_HISTORY_S: u32 = 15;
/// The longest history the product offers (60 min; the model accepts up to 24 h, which is not offered until it is measured).
pub const MAX_HISTORY_S: u32 = 3600;
/// The values of the lists (seconds): 15 s, 30 s, 1, 2, 3, 5, 10, 15, 20, 30, 60 min. A custom value is allowed within the same bounds.
pub const LENGTH_CHOICES_S: [u32; 11] = [15, 30, 60, 120, 180, 300, 600, 900, 1200, 1800, 3600];
/// Approved v1 default of the history (5 min) and of "Save last X" (5 min).
pub const DEFAULT_HISTORY_S: u32 = 300;
pub const DEFAULT_SAVE_S: u32 = 300;
/// Bytes per second of the v1 profile (20 Mb/s video) and per audio track (192 kb/s AAC): the estimate of the buffer size. The real rate is measured by
/// the pipeline; these numbers only decide whether a length is offered.
pub const VIDEO_BYTES_PER_S: u64 = 2_500_000;
pub const AUDIO_BYTES_PER_S_PER_TRACK: u64 = 24_000;
/// The buffer holds the history plus this much (ADR 0074: byte limit = history + 2 min).
pub const BUFFER_EXTRA_S: u64 = 120;
/// Free space that must remain on the buffer disk besides the buffer itself (provisional, 2 GiB).
pub const FREE_RESERVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// At most this many event-log lines wait for the application to take them.
const MAX_LOG: usize = 256;

/// The user-visible state of Instant Replay.
#[allow(
    dead_code,
    reason = "constructed by the production backend once Instant Replay is released; the controlled synthetic backend of the tests constructs all of them"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReplayState {
    /// Off: nothing is captured, no buffer exists.
    Disabled,
    /// Starting: the source and the encoder are being prepared.
    Preparing,
    /// Capturing, but no history is available yet.
    Buffering,
    /// Capturing, a history is available for Save Clip.
    HistoryAvailable,
    /// A clip is being saved (capture continues).
    SavingClip,
    /// The source is gone: capture stopped, the history until the loss stays available.
    SourceLost,
    /// The buffer disk is full: capture stopped, the history until then stays available.
    StorageFull,
    /// A fault: capture stopped, no command except switching off.
    Error,
    /// Switching off (a running save is finished first).
    Stopping,
}

/// How serious a state is (colour only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Neutral,
    Problem,
}

impl ReplayState {
    #[allow(dead_code, reason = "the tests walk every state")]
    pub const ALL: [ReplayState; 9] = [
        ReplayState::Disabled,
        ReplayState::Preparing,
        ReplayState::Buffering,
        ReplayState::HistoryAvailable,
        ReplayState::SavingClip,
        ReplayState::SourceLost,
        ReplayState::StorageFull,
        ReplayState::Error,
        ReplayState::Stopping,
    ];

    /// Stable key (event log).
    pub fn key(self) -> &'static str {
        match self {
            ReplayState::Disabled => "disabled",
            ReplayState::Preparing => "preparing",
            ReplayState::Buffering => "buffering",
            ReplayState::HistoryAvailable => "history-available",
            ReplayState::SavingClip => "saving-clip",
            ReplayState::SourceLost => "source-lost",
            ReplayState::StorageFull => "storage-full",
            ReplayState::Error => "error",
            ReplayState::Stopping => "stopping",
        }
    }

    pub fn msg(self) -> Msg {
        Msg::new(match self {
            ReplayState::Disabled => "rp.state.disabled",
            ReplayState::Preparing => "rp.state.preparing",
            ReplayState::Buffering => "rp.state.buffering",
            ReplayState::HistoryAvailable => "rp.state.history-available",
            ReplayState::SavingClip => "rp.state.saving-clip",
            ReplayState::SourceLost => "rp.state.source-lost",
            ReplayState::StorageFull => "rp.state.storage-full",
            ReplayState::Error => "rp.state.error",
            ReplayState::Stopping => "rp.state.stopping",
        })
    }

    pub fn tone(self) -> Tone {
        match self {
            ReplayState::HistoryAvailable | ReplayState::SavingClip => Tone::Ok,
            ReplayState::SourceLost | ReplayState::StorageFull | ReplayState::Error => {
                Tone::Problem
            }
            _ => Tone::Neutral,
        }
    }

    /// Whether the pipeline is capturing right now (it keeps adding material to the buffer).
    pub fn capturing(self) -> bool {
        matches!(
            self,
            ReplayState::Preparing
                | ReplayState::Buffering
                | ReplayState::HistoryAvailable
                | ReplayState::SavingClip
        )
    }
}

/// Why Instant Replay cannot work now.
#[allow(
    dead_code,
    reason = "constructed by the production backend once Instant Replay is released; the controlled synthetic backend of the tests constructs all of them"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    /// This version does not release Instant Replay.
    NotReleased,
    /// No source was chosen (nothing is chosen automatically).
    NoSource,
    SourceLost,
    StorageFull,
    /// A fault of the pipeline; the code is a stable identifier, never a path or a title.
    Fault(&'static str),
}

impl Unavailable {
    pub fn key(self) -> &'static str {
        match self {
            Unavailable::NotReleased => "not-released",
            Unavailable::NoSource => "no-source",
            Unavailable::SourceLost => "source-lost",
            Unavailable::StorageFull => "storage-full",
            Unavailable::Fault(_) => "fault",
        }
    }

    pub fn msg(self) -> Msg {
        match self {
            Unavailable::NotReleased => Msg::new("rp.unavail.not-released"),
            Unavailable::NoSource => Msg::new("rp.unavail.no-source"),
            Unavailable::SourceLost => Msg::new("rp.unavail.source-lost"),
            Unavailable::StorageFull => Msg::new("rp.unavail.storage-full"),
            Unavailable::Fault(code) => Msg::new("rp.unavail.fault").text("code", code),
        }
    }
}

/// The state of one audio source (every source has its own track; no source is mixed into another).
#[allow(
    dead_code,
    reason = "constructed by the production backend once Instant Replay is released; the controlled synthetic backend of the tests constructs all of them"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioState {
    Active,
    /// The source disappeared; its track stays in the clip (silent) with the same length.
    Lost,
    /// Switched off by the user: no track.
    Off,
}

impl AudioState {
    pub fn msg(self) -> Msg {
        Msg::new(match self {
            AudioState::Active => "rp.audio.active",
            AudioState::Lost => "rp.audio.lost",
            AudioState::Off => "rp.audio.off",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSource {
    /// The name shown to the user (never written to a log).
    pub label: String,
    pub state: AudioState,
}

/// How many finished save commands the section remembers (the oldest is forgotten first): a bounded list, never a growing log.
pub const RECENT_SAVES_MAX: usize = 8;

/// One accepted save command and what became of it (Task 053): every accepted command ends in exactly one entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveEntry {
    /// The identifier the engine gave the command when it accepted it.
    pub id: u64,
    pub report: SaveReport,
}

/// The result of a Save Clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveReport {
    pub requested_ms: u64,
    pub actual_ms: u64,
    pub outcome: SaveResult,
}

#[allow(
    dead_code,
    reason = "constructed by the production backend once Instant Replay is released; the controlled synthetic backend of the tests constructs all of them"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveResult {
    /// The clip is a finished file in the library. `complete` = it has exactly the requested length.
    Completed {
        complete: bool,
    },
    Cancelled,
    /// No clip was published; the code is a stable identifier.
    Failed(&'static str),
}

/// One snapshot of everything the Instant Replay section shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayStatus {
    pub state: ReplayState,
    /// The chosen source as shown to the user (never written to a log).
    pub source: Option<String>,
    /// The history that Save Clip could give now at most.
    pub available_ms: u64,
    /// The configured history.
    pub configured_ms: u64,
    pub buffer_bytes: u64,
    pub buffer_limit_bytes: u64,
    /// Free space of the buffer disk, when the backend knows it.
    pub free_disk_bytes: Option<u64>,
    pub audio: Vec<AudioSource>,
    pub saves_running: u32,
    pub unavailable: Option<Unavailable>,
    /// The save that finished LAST (by the moment it finished, not by the order it was collected in).
    pub last_save: Option<SaveReport>,
    /// The finished saves, oldest first, at most [`RECENT_SAVES_MAX`]; clips still being saved are counted by `saves_running`.
    pub recent_saves: Vec<SaveEntry>,
}

impl ReplayStatus {
    /// The status of an Instant Replay that is off, with the given configured history.
    pub fn disabled(configured_s: u32, unavailable: Option<Unavailable>) -> ReplayStatus {
        ReplayStatus {
            state: ReplayState::Disabled,
            source: None,
            available_ms: 0,
            configured_ms: u64::from(configured_s) * 1000,
            buffer_bytes: 0,
            buffer_limit_bytes: 0,
            free_disk_bytes: None,
            audio: Vec::new(),
            saves_running: 0,
            unavailable,
            last_save: None,
            recent_saves: Vec::new(),
        }
    }
}

/// Why a command was refused. The text is shown next to the control and, for a hotkey, the section opens (a hotkey never fails silently).
#[allow(
    dead_code,
    reason = "constructed by the production backend once Instant Replay is released; the controlled synthetic backend of the tests constructs all of them"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    NotReleased,
    /// No source is chosen: nothing is chosen automatically.
    NoSource,
    /// Save Clip while Instant Replay is off.
    NotEnabled,
    /// There is no material in the buffer: no empty clip is made.
    NoHistory,
    /// The length is outside the offered range.
    InvalidLength,
    /// The length is longer than the configured history.
    ExceedsHistory,
    /// The limit of simultaneous saves is reached.
    TooManySaves,
    /// The buffer disk is too small for the configured history.
    DiskTooSmall,
    Stopping,
    Preparing,
    Error,
    /// The source is not available (lost): Instant Replay cannot start.
    SourceUnavailable,
}

impl Refusal {
    pub fn key(self) -> &'static str {
        match self {
            Refusal::NotReleased => "refused-not-released",
            Refusal::NoSource => "refused-no-source",
            Refusal::NotEnabled => "refused-not-enabled",
            Refusal::NoHistory => "refused-no-history",
            Refusal::InvalidLength => "refused-invalid-length",
            Refusal::ExceedsHistory => "refused-exceeds-history",
            Refusal::TooManySaves => "refused-too-many-saves",
            Refusal::DiskTooSmall => "refused-disk-too-small",
            Refusal::Stopping => "refused-stopping",
            Refusal::Preparing => "refused-preparing",
            Refusal::Error => "refused-error",
            Refusal::SourceUnavailable => "refused-source-unavailable",
        }
    }

    pub fn msg(self) -> Msg {
        Msg::new(match self {
            Refusal::NotReleased => "rp.refuse.not-released",
            Refusal::NoSource => "rp.refuse.no-source",
            Refusal::NotEnabled => "rp.refuse.not-enabled",
            Refusal::NoHistory => "rp.refuse.no-history",
            Refusal::InvalidLength => "rp.refuse.invalid-length",
            Refusal::ExceedsHistory => "rp.refuse.exceeds-history",
            Refusal::TooManySaves => "rp.refuse.too-many-saves",
            Refusal::DiskTooSmall => "rp.refuse.disk-too-small",
            Refusal::Stopping => "rp.refuse.stopping",
            Refusal::Preparing => "rp.refuse.preparing",
            Refusal::Error => "rp.refuse.error",
            Refusal::SourceUnavailable => "rp.refuse.source-unavailable",
        })
    }
}

/// What the user asks Instant Replay to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayCommand {
    Enable,
    Disable,
    /// Switch on when off, off otherwise (the hotkey).
    Toggle,
    /// Save the last `secs` seconds (`T` = the moment the command is accepted; ADR 0074).
    SaveLast(u32),
}

/// Where a command came from (event log; the hotkey gets the burst protection and a visible refusal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Button,
    Hotkey,
}

impl Origin {
    fn key(self) -> &'static str {
        match self {
            Origin::Button => "button",
            Origin::Hotkey => "hotkey",
        }
    }
}

/// What a command did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Enabled,
    /// Switching off was started (it ends at once, or after a running save).
    Disabling,
    /// The save was accepted. `shorter` = the buffer holds less than requested, so the clip will be explicitly shorter.
    SaveAccepted {
        requested_ms: u64,
        shorter: bool,
    },
    /// Nothing was done, and nothing needs to be shown (a burst of one press, a transition in progress, already in the wanted state).
    Ignored(&'static str),
    Refused(Refusal),
}

impl Outcome {
    pub fn key(self) -> &'static str {
        match self {
            Outcome::Enabled => "enabled",
            Outcome::Disabling => "disabling",
            Outcome::SaveAccepted { shorter: false, .. } => "save-accepted",
            Outcome::SaveAccepted { shorter: true, .. } => "save-accepted-shorter",
            Outcome::Ignored(k) => k,
            Outcome::Refused(r) => r.key(),
        }
    }
}

/// A save the backend accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveAccepted {
    pub requested_ms: u64,
    /// The history the buffer holds at the moment of acceptance.
    pub available_ms: u64,
}

/// What a capture pipeline offers to the section. Implementations never choose a source, never mix history of two sources and never publish a clip
/// that is not finished.
pub trait ReplayBackend: std::fmt::Debug {
    fn status(&self) -> ReplayStatus;
    /// Starts capturing the chosen source. `Err(NoSource)` when none is chosen; the backend never selects one.
    fn enable(&mut self) -> Result<(), Refusal>;
    /// Stops capturing; a running save is finished first (state `Stopping`).
    fn disable(&mut self);
    /// Accepts a save of the last `secs` seconds. Capture continues. `accepted_at` is the moment the command was accepted (the controller's `now`):
    /// `T` of the clip is that moment on the session timeline and is never recomputed (Task 050).
    fn save_last(&mut self, secs: u32, accepted_at: Instant) -> Result<SaveAccepted, Refusal>;
    /// True when the folder lies inside, or contains, the private buffer of a running session: the library must not add it (L-324).
    fn folder_conflict(&self, _folder: &std::path::Path) -> bool {
        false
    }
    /// The history to keep. A shorter history frees material, a longer one does not bring back anything.
    fn set_history_s(&mut self, secs: u32) -> Result<(), LengthProblem>;
    /// Moves background work forward by `elapsed` (called from the application's tick).
    fn tick(&mut self, elapsed: Duration);
}

/// The production backend of this version: Instant Replay is not released, so nothing is captured and every command is refused with the reason.
#[derive(Debug, Clone)]
pub struct NotReleasedBackend {
    history_s: u32,
}

impl NotReleasedBackend {
    pub fn new(history_s: u32) -> Self {
        NotReleasedBackend { history_s }
    }
}

impl ReplayBackend for NotReleasedBackend {
    fn status(&self) -> ReplayStatus {
        ReplayStatus::disabled(self.history_s, Some(Unavailable::NotReleased))
    }
    fn enable(&mut self) -> Result<(), Refusal> {
        Err(Refusal::NotReleased)
    }
    fn disable(&mut self) {}
    fn save_last(&mut self, _secs: u32, _accepted_at: Instant) -> Result<SaveAccepted, Refusal> {
        Err(Refusal::NotReleased)
    }
    fn set_history_s(&mut self, secs: u32) -> Result<(), LengthProblem> {
        self.history_s = secs;
        Ok(())
    }
    fn tick(&mut self, _elapsed: Duration) {}
}

// ------------------------------------------------------------------------------------------------------------------------------------------------
// Lengths and limits
// ------------------------------------------------------------------------------------------------------------------------------------------------

/// Why a length is not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LengthProblem {
    TooShort,
    TooLong,
    /// "Save last X": X is longer than the configured history.
    ExceedsHistory,
    /// The buffer disk has not enough free space for this history.
    DiskTooSmall {
        need: u64,
        free: u64,
    },
}

impl LengthProblem {
    pub fn msg(self) -> Msg {
        match self {
            LengthProblem::TooShort => {
                Msg::new("rp.length.too-short").num("min", i64::from(MIN_HISTORY_S))
            }
            LengthProblem::TooLong => {
                Msg::new("rp.length.too-long").num("max", i64::from(MAX_HISTORY_S / 60))
            }
            LengthProblem::ExceedsHistory => Msg::new("rp.length.exceeds-history"),
            LengthProblem::DiskTooSmall { need, free } => Msg::new("rp.length.disk-too-small")
                .text("need", fmt_bytes(need))
                .text("free", fmt_bytes(free)),
        }
    }
}

/// The byte limit of a buffer that keeps `history_s` seconds with `audio_tracks` audio tracks (history + 2 min, ADR 0074).
pub fn buffer_limit_bytes(history_s: u32, audio_tracks: u32) -> u64 {
    let per_s = VIDEO_BYTES_PER_S + u64::from(audio_tracks) * AUDIO_BYTES_PER_S_PER_TRACK;
    (u64::from(history_s) + BUFFER_EXTRA_S) * per_s
}

/// Checks a history length against the bounds and, when the free space is known, against the disk.
pub fn validate_history_s(
    secs: u32,
    audio_tracks: u32,
    free_disk_bytes: Option<u64>,
) -> Result<u32, LengthProblem> {
    if secs < MIN_HISTORY_S {
        return Err(LengthProblem::TooShort);
    }
    if secs > MAX_HISTORY_S {
        return Err(LengthProblem::TooLong);
    }
    if let Some(free) = free_disk_bytes {
        let need = buffer_limit_bytes(secs, audio_tracks).saturating_add(FREE_RESERVE_BYTES);
        if need > free {
            return Err(LengthProblem::DiskTooSmall { need, free });
        }
    }
    Ok(secs)
}

/// Checks the length of "Save last X" against the bounds and the configured history.
pub fn validate_save_s(secs: u32, history_s: u32) -> Result<u32, LengthProblem> {
    if secs < MIN_HISTORY_S {
        return Err(LengthProblem::TooShort);
    }
    if secs > MAX_HISTORY_S {
        return Err(LengthProblem::TooLong);
    }
    if secs > history_s {
        return Err(LengthProblem::ExceedsHistory);
    }
    Ok(secs)
}

/// The values of the history list with whether each is offered now (`None` = the whole list is offered).
pub fn history_choices(audio_tracks: u32, free_disk_bytes: Option<u64>) -> Vec<(u32, bool)> {
    LENGTH_CHOICES_S
        .iter()
        .map(|&s| {
            (
                s,
                validate_history_s(s, audio_tracks, free_disk_bytes).is_ok(),
            )
        })
        .collect()
}

/// The values of the "Save last X" list with whether each is offered (not longer than the history).
pub fn save_choices(history_s: u32) -> Vec<(u32, bool)> {
    LENGTH_CHOICES_S
        .iter()
        .map(|&s| (s, validate_save_s(s, history_s).is_ok()))
        .collect()
}

/// `m:ss` or `h:mm:ss` (numbers only: the same in every language).
pub fn fmt_clock(ms: u64) -> String {
    let total = ms / 1000;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A size in MB or GB with one decimal (numbers and the unit only).
pub fn fmt_bytes(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * MB;
    if bytes >= GB {
        format!("{}.{} GB", bytes / GB, (bytes % GB) * 10 / GB)
    } else {
        format!("{}.{} MB", bytes / MB, (bytes % MB) * 10 / MB)
    }
}

// ------------------------------------------------------------------------------------------------------------------------------------------------
// Settings (replay.txt)
// ------------------------------------------------------------------------------------------------------------------------------------------------

/// The name of the settings file in the settings folder.
pub const FILE_NAME: &str = "replay.txt";
const FORMAT: u32 = 1;
const MAX_FILE_BYTES: u64 = 4 * 1024;

/// What the user configured. Capture itself is not part of it: Instant Replay is OFF at every start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplaySettings {
    pub history_s: u32,
    pub save_s: u32,
}

impl Default for ReplaySettings {
    fn default() -> Self {
        ReplaySettings {
            history_s: DEFAULT_HISTORY_S,
            save_s: DEFAULT_SAVE_S,
        }
    }
}

/// Why the settings file was not used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadProblem {
    Damaged(String),
    /// A newer (or unknown) format: the file is never overwritten implicitly.
    Unsupported(u32),
    Unreadable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    Loaded,
    Missing,
    Problem(LoadProblem),
}

impl ReplaySettings {
    pub fn encode(&self) -> String {
        format!(
            "# MomentForge — Instant Replay settings\nformat={FORMAT}\nhistory_s={}\nsave_s={}\n",
            self.history_s, self.save_s
        )
    }

    /// Strict: an unknown or repeated key, a bad value, a value outside the offered range, `save_s` longer than `history_s` or a missing line makes the
    /// whole file damaged (the caller then uses the defaults).
    pub fn decode(text: &str) -> Result<ReplaySettings, LoadProblem> {
        let mut seen: Vec<&str> = Vec::new();
        let (mut format, mut history, mut save) = (None, None, None);
        for (no, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = |why: &str| LoadProblem::Damaged(format!("line {}: {why}", no + 1));
            let Some((k, v)) = line.split_once('=') else {
                return Err(bad("missing-equals"));
            };
            let (k, v) = (k.trim(), v.trim());
            if seen.contains(&k) {
                return Err(bad("repeated-key"));
            }
            seen.push(k);
            let n: u32 = v.parse().map_err(|_| bad("bad-number"))?;
            match k {
                "format" => {
                    if n != FORMAT {
                        return Err(LoadProblem::Unsupported(n));
                    }
                    format = Some(n);
                }
                "history_s" => history = Some(n),
                "save_s" => save = Some(n),
                _ => return Err(bad("unknown-key")),
            }
        }
        if format.is_none() {
            return Err(LoadProblem::Damaged("missing-format-line".into()));
        }
        let (Some(history_s), Some(save_s)) = (history, save) else {
            return Err(LoadProblem::Damaged("missing-setting".into()));
        };
        let bad_range = |why: &str| LoadProblem::Damaged(why.to_string());
        validate_history_s(history_s, 0, None).map_err(|_| bad_range("history-out-of-range"))?;
        validate_save_s(save_s, history_s).map_err(|_| bad_range("save-out-of-range"))?;
        Ok(ReplaySettings { history_s, save_s })
    }
}

/// Reads the settings file; anything but a good file gives the defaults and the reason.
pub fn load(path: &Path) -> (ReplaySettings, LoadStatus) {
    let def = ReplaySettings::default();
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (def, LoadStatus::Missing),
        Err(e) => {
            return (
                def,
                LoadStatus::Problem(LoadProblem::Unreadable(e.kind().to_string())),
            );
        }
        Ok(m) if m.len() > MAX_FILE_BYTES => {
            return (
                def,
                LoadStatus::Problem(LoadProblem::Damaged("file-too-large".into())),
            );
        }
        Ok(_) => {}
    }
    let text = match std::fs::read(path).map(String::from_utf8) {
        Ok(Ok(t)) => t,
        Ok(Err(_)) => {
            return (
                def,
                LoadStatus::Problem(LoadProblem::Damaged("not-utf8".into())),
            );
        }
        Err(e) => {
            return (
                def,
                LoadStatus::Problem(LoadProblem::Unreadable(e.kind().to_string())),
            );
        }
    };
    match ReplaySettings::decode(&text) {
        Ok(s) => (s, LoadStatus::Loaded),
        Err(p) => (def, LoadStatus::Problem(p)),
    }
}

/// Writes the settings atomically (a temporary file in the same folder, flushed, then renamed over the old file).
pub fn save(path: &Path, s: &ReplaySettings) -> std::io::Result<()> {
    use std::io::Write as _;
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("no parent folder"))?;
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("txt.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(s.encode().as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

// ------------------------------------------------------------------------------------------------------------------------------------------------
// The controller: one contract for buttons and hotkeys
// ------------------------------------------------------------------------------------------------------------------------------------------------

/// Decides every command of the Instant Replay section. The buttons and the hotkeys call [`ReplayController::command`].
#[derive(Debug)]
pub struct ReplayController {
    backend: Box<dyn ReplayBackend>,
    settings: ReplaySettings,
    last_toggle: Option<Instant>,
    last_save: Option<Instant>,
    /// The last refusal (shown next to the controls until the next accepted command).
    last_refusal: Option<(Origin, Refusal)>,
    log: Vec<(String, String)>,
}

impl ReplayController {
    pub fn new(backend: Box<dyn ReplayBackend>, settings: ReplaySettings) -> Self {
        ReplayController {
            backend,
            settings,
            last_toggle: None,
            last_save: None,
            last_refusal: None,
            log: Vec::new(),
        }
    }

    pub fn status(&self) -> ReplayStatus {
        self.backend.status()
    }

    /// True when adding this folder to the library would put the private buffer of a running session under (or around) a library root.
    pub fn folder_conflict(&self, folder: &std::path::Path) -> bool {
        self.backend.folder_conflict(folder)
    }

    pub fn settings(&self) -> ReplaySettings {
        self.settings
    }

    pub fn last_refusal(&self) -> Option<(Origin, Refusal)> {
        self.last_refusal
    }

    /// Event-log lines (no titles, no paths, no key presses: command, origin, outcome, lengths in seconds, states).
    pub fn take_log(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.log)
    }

    fn push_log(&mut self, kind: &str, fields: String) {
        if self.log.len() < MAX_LOG {
            self.log.push((kind.to_string(), fields));
        }
    }

    pub fn tick(&mut self, elapsed: Duration) {
        let before = self.backend.status().state;
        self.backend.tick(elapsed);
        let after = self.backend.status();
        if before != after.state {
            let why = after
                .unavailable
                .map_or(String::new(), |u| format!(",\"reason\":\"{}\"", u.key()));
            self.push_log(
                "replay-state",
                format!(
                    "\"from\":\"{}\",\"to\":\"{}\"{why}",
                    before.key(),
                    after.state.key()
                ),
            );
        }
    }

    /// The one action contract of the buttons and the hotkeys.
    pub fn command(&mut self, cmd: ReplayCommand, origin: Origin, now: Instant) -> Outcome {
        let outcome = self.command_inner(cmd, origin, now);
        match outcome {
            Outcome::Refused(r) => self.last_refusal = Some((origin, r)),
            Outcome::Ignored(_) => {}
            _ => self.last_refusal = None,
        }
        let (c, secs) = match cmd {
            ReplayCommand::Enable => ("enable", None),
            ReplayCommand::Disable => ("disable", None),
            ReplayCommand::Toggle => ("toggle", None),
            ReplayCommand::SaveLast(s) => ("save", Some(s)),
        };
        let len = secs.map_or(String::new(), |s| format!(",\"secs\":{s}"));
        self.push_log(
            "replay-command",
            format!(
                "\"cmd\":\"{c}\",\"origin\":\"{}\",\"outcome\":\"{}\"{len}",
                origin.key(),
                outcome.key()
            ),
        );
        outcome
    }

    fn burst(last: Option<Instant>, now: Instant) -> bool {
        last.is_some_and(|t| now.saturating_duration_since(t) < HOTKEY_MIN_INTERVAL)
    }

    fn command_inner(&mut self, cmd: ReplayCommand, origin: Origin, now: Instant) -> Outcome {
        let st = self.backend.status();
        // not released: the reason is the same for every command, whatever the settings are (switching off is a no-op: nothing is on)
        if st.unavailable == Some(Unavailable::NotReleased) {
            return match cmd {
                ReplayCommand::Disable => Outcome::Ignored("ignored-already-off"),
                _ => Outcome::Refused(Refusal::NotReleased),
            };
        }
        match cmd {
            ReplayCommand::Enable | ReplayCommand::Disable | ReplayCommand::Toggle => {
                if origin == Origin::Hotkey && Self::burst(self.last_toggle, now) {
                    return Outcome::Ignored("ignored-burst");
                }
                let resolved = match cmd {
                    ReplayCommand::Toggle => match st.state {
                        ReplayState::Stopping => return Outcome::Ignored("ignored-transition"),
                        ReplayState::Disabled => ReplayCommand::Enable,
                        _ => ReplayCommand::Disable,
                    },
                    c => c,
                };
                if origin == Origin::Hotkey {
                    self.last_toggle = Some(now);
                }
                if resolved == ReplayCommand::Disable {
                    return match st.state {
                        ReplayState::Disabled => Outcome::Ignored("ignored-already-off"),
                        ReplayState::Stopping => Outcome::Ignored("ignored-transition"),
                        _ => {
                            self.backend.disable();
                            Outcome::Disabling
                        }
                    };
                }
                // enable
                if st.state == ReplayState::Stopping {
                    return Outcome::Ignored("ignored-transition");
                }
                if st.state != ReplayState::Disabled {
                    return Outcome::Ignored("ignored-already-on");
                }
                match self.backend.enable() {
                    Ok(()) => Outcome::Enabled,
                    Err(r) => Outcome::Refused(r),
                }
            }
            ReplayCommand::SaveLast(secs) => {
                if origin == Origin::Hotkey && Self::burst(self.last_save, now) {
                    return Outcome::Ignored("ignored-burst");
                }
                if origin == Origin::Hotkey {
                    self.last_save = Some(now);
                }
                if let Err(p) = validate_save_s(secs, self.settings.history_s) {
                    return Outcome::Refused(match p {
                        LengthProblem::ExceedsHistory => Refusal::ExceedsHistory,
                        _ => Refusal::InvalidLength,
                    });
                }
                match st.state {
                    ReplayState::Disabled => return Outcome::Refused(Refusal::NotEnabled),
                    ReplayState::Stopping => return Outcome::Refused(Refusal::Stopping),
                    ReplayState::Error => return Outcome::Refused(Refusal::Error),
                    ReplayState::Preparing => return Outcome::Refused(Refusal::Preparing),
                    _ => {}
                }
                // no material = no clip (never an empty file)
                if st.available_ms == 0 {
                    return Outcome::Refused(Refusal::NoHistory);
                }
                match self.backend.save_last(secs, now) {
                    Ok(a) => Outcome::SaveAccepted {
                        requested_ms: a.requested_ms,
                        shorter: a.available_ms < a.requested_ms,
                    },
                    Err(r) => Outcome::Refused(r),
                }
            }
        }
    }

    /// Changes the configured history. The new value is validated against the bounds and the free space; "Save last X" is lowered to the history when it
    /// would be longer (returns `true` then, the caller tells the user).
    pub fn set_history_s(&mut self, secs: u32) -> Result<bool, LengthProblem> {
        let st = self.backend.status();
        let tracks = u32::try_from(
            st.audio
                .iter()
                .filter(|a| a.state != AudioState::Off)
                .count(),
        )
        .unwrap_or(u32::MAX);
        validate_history_s(secs, tracks, st.free_disk_bytes)?;
        self.backend.set_history_s(secs)?;
        self.settings.history_s = secs;
        let clamped = self.settings.save_s > secs;
        if clamped {
            self.settings.save_s = secs;
        }
        self.push_log(
            "replay-settings",
            format!(
                "\"history_s\":{},\"save_s\":{}",
                self.settings.history_s, self.settings.save_s
            ),
        );
        Ok(clamped)
    }

    /// Changes the length of "Save last X".
    pub fn set_save_s(&mut self, secs: u32) -> Result<(), LengthProblem> {
        validate_save_s(secs, self.settings.history_s)?;
        self.settings.save_s = secs;
        self.push_log(
            "replay-settings",
            format!(
                "\"history_s\":{},\"save_s\":{}",
                self.settings.history_s, self.settings.save_s
            ),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    /// A backend that does whatever it is asked. The contract of the section must hold in the controller; it must not depend on a careful backend.
    #[derive(Debug)]
    struct Naive {
        status: ReplayStatus,
        saves: Rc<Cell<u32>>,
        enables: Rc<Cell<u32>>,
    }

    impl ReplayBackend for Naive {
        fn status(&self) -> ReplayStatus {
            self.status.clone()
        }
        fn enable(&mut self) -> Result<(), Refusal> {
            self.enables.set(self.enables.get() + 1);
            Ok(())
        }
        fn disable(&mut self) {}
        fn save_last(&mut self, secs: u32, _accepted_at: Instant) -> Result<SaveAccepted, Refusal> {
            self.saves.set(self.saves.get() + 1);
            Ok(SaveAccepted {
                requested_ms: u64::from(secs) * 1000,
                available_ms: self.status.available_ms,
            })
        }
        fn set_history_s(&mut self, _secs: u32) -> Result<(), LengthProblem> {
            Ok(())
        }
        fn tick(&mut self, _elapsed: Duration) {}
    }

    fn naive(state: ReplayState, available_ms: u64) -> (ReplayController, Rc<Cell<u32>>) {
        let saves = Rc::new(Cell::new(0));
        let mut status = ReplayStatus::disabled(300, None);
        status.state = state;
        status.available_ms = available_ms;
        status.source = Some("x".into());
        let b = Naive {
            status,
            saves: saves.clone(),
            enables: Rc::new(Cell::new(0)),
        };
        (
            ReplayController::new(Box::new(b), ReplaySettings::default()),
            saves,
        )
    }

    #[test]
    fn the_controller_never_asks_a_backend_for_a_clip_that_cannot_exist() {
        let now = Instant::now();
        let cases = [
            (ReplayState::Disabled, 60_000, Refusal::NotEnabled),
            (ReplayState::Preparing, 0, Refusal::Preparing),
            (ReplayState::Buffering, 0, Refusal::NoHistory),
            (ReplayState::HistoryAvailable, 0, Refusal::NoHistory),
            (ReplayState::Error, 60_000, Refusal::Error),
            (ReplayState::Stopping, 60_000, Refusal::Stopping),
        ];
        for (state, avail, want) in cases {
            let (mut c, saves) = naive(state, avail);
            assert_eq!(
                c.command(ReplayCommand::SaveLast(60), Origin::Button, now),
                Outcome::Refused(want),
                "{state:?}"
            );
            assert_eq!(saves.get(), 0, "the backend was not asked in {state:?}");
        }
        // lengths outside the range or longer than the buffer never reach the backend either
        for secs in [0, MIN_HISTORY_S - 1, MAX_HISTORY_S + 1, 301] {
            let (mut c, saves) = naive(ReplayState::HistoryAvailable, 60_000);
            let o = c.command(ReplayCommand::SaveLast(secs), Origin::Hotkey, now);
            assert!(matches!(o, Outcome::Refused(_)), "{secs}: {o:?}");
            assert_eq!(saves.get(), 0, "{secs}");
        }
        // with material and a good length it goes through, and a shorter buffer is said to be shorter
        for state in [
            ReplayState::HistoryAvailable,
            ReplayState::SavingClip,
            ReplayState::SourceLost,
            ReplayState::StorageFull,
        ] {
            let (mut c, saves) = naive(state, 60_000);
            assert!(
                matches!(
                    c.command(ReplayCommand::SaveLast(60), Origin::Button, now),
                    Outcome::SaveAccepted {
                        requested_ms: 60_000,
                        shorter: false
                    }
                ),
                "{state:?}"
            );
            assert_eq!(saves.get(), 1);
        }
    }

    #[test]
    fn the_settings_file_is_strict_and_round_trips() {
        let s = ReplaySettings {
            history_s: 600,
            save_s: 120,
        };
        assert_eq!(ReplaySettings::decode(&s.encode()), Ok(s));
        assert_eq!(
            ReplaySettings::decode("# a comment\n\nformat=1\nhistory_s=300\nsave_s=60\n"),
            Ok(ReplaySettings {
                history_s: 300,
                save_s: 60
            })
        );
        for bad in [
            "format=1\nhistory_s=300\n",
            "history_s=300\nsave_s=60\n",
            "format=1\nhistory_s=300\nsave_s=60\nsave_s=60\n",
            "format=1\nhistory_s=300\nsave_s=60\nx=1\n",
            "format=1\nhistory_s=14\nsave_s=14\n",
            "format=1\nhistory_s=3601\nsave_s=60\n",
            "format=1\nhistory_s=60\nsave_s=120\n",
            "format=1\nhistory_s=abc\nsave_s=60\n",
            "format=1\nhistory_s=-5\nsave_s=60\n",
            "format=1\nhistory_s 300\nsave_s=60\n",
            "garbage",
        ] {
            assert!(
                matches!(ReplaySettings::decode(bad), Err(LoadProblem::Damaged(_))),
                "{bad:?}"
            );
        }
        assert_eq!(
            ReplaySettings::decode("format=2\nhistory_s=300\nsave_s=60\n"),
            Err(LoadProblem::Unsupported(2))
        );
    }

    #[test]
    fn load_and_save_use_only_the_given_folder_and_bad_files_give_the_defaults() {
        let d = std::env::temp_dir().join(format!("mf-replay-model-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = d.join(FILE_NAME);
        assert_eq!(
            load(&f),
            (ReplaySettings::default(), LoadStatus::Missing),
            "no folder, no file: the defaults"
        );
        let s = ReplaySettings {
            history_s: 900,
            save_s: 180,
        };
        save(&f, &s).expect("saved");
        assert_eq!(load(&f), (s, LoadStatus::Loaded));
        assert!(
            !f.with_extension("txt.tmp").exists(),
            "no temporary file is left"
        );
        std::fs::write(&f, [0xff, 0xfe, 0x00]).expect("w");
        assert_eq!(
            load(&f),
            (
                ReplaySettings::default(),
                LoadStatus::Problem(LoadProblem::Damaged("not-utf8".into()))
            )
        );
        std::fs::write(&f, "x".repeat(5000)).expect("w");
        assert_eq!(
            load(&f),
            (
                ReplaySettings::default(),
                LoadStatus::Problem(LoadProblem::Damaged("file-too-large".into()))
            )
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_numbers_and_the_lists_follow_the_approved_limits() {
        assert!(LENGTH_CHOICES_S.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(LENGTH_CHOICES_S.first(), Some(&MIN_HISTORY_S));
        assert_eq!(LENGTH_CHOICES_S.last(), Some(&MAX_HISTORY_S));
        assert_eq!(
            LENGTH_CHOICES_S,
            [15, 30, 60, 120, 180, 300, 600, 900, 1200, 1800, 3600],
            "15 s, 30 s, 1, 2, 3, 5, 10, 15, 20, 30, 60 min"
        );
        assert!(LENGTH_CHOICES_S.contains(&DEFAULT_HISTORY_S) && DEFAULT_HISTORY_S == 300);
        // 5 min at 20 Mb/s + two minutes extra
        assert_eq!(buffer_limit_bytes(300, 0), 420 * VIDEO_BYTES_PER_S);
        assert_eq!(
            buffer_limit_bytes(300, 3),
            420 * (VIDEO_BYTES_PER_S + 3 * AUDIO_BYTES_PER_S_PER_TRACK)
        );
        assert_eq!(fmt_clock(0), "0:00");
        assert_eq!(fmt_clock(59_999), "0:59");
        assert_eq!(fmt_clock(65_000), "1:05");
        assert_eq!(fmt_clock(3_600_000), "1:00:00");
        assert_eq!(fmt_bytes(0), "0.0 MB");
        assert_eq!(fmt_bytes(1024 * 1024 * 3 / 2), "1.5 MB");
        assert_eq!(fmt_bytes(5 * 1024 * 1024 * 1024 / 2), "2.5 GB");
        // nine distinct states, only four of them are capturing, the problems are the three stopped ones
        let keys: std::collections::HashSet<_> = ReplayState::ALL.iter().map(|s| s.key()).collect();
        assert_eq!(keys.len(), 9);
        let capturing: Vec<_> = ReplayState::ALL.iter().filter(|s| s.capturing()).collect();
        assert_eq!(capturing.len(), 4);
        let problems = ReplayState::ALL
            .iter()
            .filter(|s| s.tone() == Tone::Problem)
            .count();
        assert_eq!(problems, 3);
    }
}
