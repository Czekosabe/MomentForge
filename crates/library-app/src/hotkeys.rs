//! Configurable global hotkeys (Task 035, Phase 06-I, ADR 0067): the pure model. No unsafe code and no system calls live here.
//!
//! * [`HotkeyAction`]: what a hotkey can do. Only [`HotkeyAction::ToggleRecording`] has a working function; the other actions exist only as
//!   identifiers with a default combination (they are never registered and the panel shows them as unavailable).
//! * [`Binding`]: modifiers + one key from an allowlist; [`Binding::problem`] refuses combinations that are reserved by Windows, that are AltGr on
//!   the Polish layout, that are too common (editing shortcuts and menu accelerators of other programs) or that are local MomentForge shortcuts.
//! * [`HotkeyConfig`]: the master switch, and per implemented action a combination and its own switch. The master switch never changes the
//!   assignments. Stored as text (`format=1`) with an atomic write; a missing, damaged or unsupported file never enables hotkeys implicitly.
//! * [`Registrar`]: reconciles the wanted registrations with what is registered, over the [`HotkeySys`] abstraction (the real one is in
//!   `hotkey_sys.rs`, a fake one in the tests). Every new registration gets a fresh id; a change registers the new combination first and releases
//!   the old one only after that succeeded; a release that fails leaves the entry disarmed (it never triggers anything again).

#![forbid(unsafe_code)]

use std::fmt;
use std::path::Path;

use crate::replay_model::INSTANT_REPLAY_RELEASED;

/// `MOD_ALT`, `MOD_CONTROL`, `MOD_SHIFT`, `MOD_WIN` of `RegisterHotKey` (Microsoft Learn, read 2026-12-12).
pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
/// `MOD_NOREPEAT`: holding the keys down does not produce more notifications.
pub const MOD_NOREPEAT: u32 = 0x4000;
/// Highest id an application may use with `RegisterHotKey` (`0x0000`..=`0xBFFF`; this module uses 1..=0xBFFF).
pub const MAX_ID: u16 = 0xBFFF;
/// `ERROR_HOTKEY_ALREADY_REGISTERED`.
pub const ERROR_HOTKEY_ALREADY_REGISTERED: u32 = 1409;
/// `ERROR_HOTKEY_NOT_REGISTERED`.
pub const ERROR_HOTKEY_NOT_REGISTERED: u32 = 1419;
/// The version of the settings file this program writes and reads.
pub const FORMAT: u32 = 1;
/// The settings file below the settings folder of the data root.
pub const FILE_NAME: &str = "hotkeys.txt";
/// The settings file is small; anything larger is not a settings file of this program.
const MAX_FILE_BYTES: u64 = 16 * 1024;

/// What a hotkey can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    /// Start or stop the recording of the window chosen in "Nagrywanie okna" (the same action as the buttons).
    ToggleRecording,
    /// Save the last X of Instant Replay (X = the "Save last" length of the Instant Replay settings). Available (configurable, registered) only when
    /// Instant Replay is released (`INSTANT_REPLAY_RELEASED`, Task 048); until then it is never registered.
    SaveReplay,
    /// Switch Instant Replay on/off. Available only when Instant Replay is released (Task 048); until then it is never registered.
    ToggleReplay,
    /// Future: mute/unmute the microphone. Not implemented: never registered.
    ToggleMicMute,
}

impl HotkeyAction {
    /// Every action, in the order of the panel.
    pub const ALL: [HotkeyAction; 4] = [
        HotkeyAction::ToggleRecording,
        HotkeyAction::SaveReplay,
        HotkeyAction::ToggleReplay,
        HotkeyAction::ToggleMicMute,
    ];

    /// Stable key (settings file, event log).
    pub fn key(self) -> &'static str {
        match self {
            HotkeyAction::ToggleRecording => "toggle-recording",
            HotkeyAction::SaveReplay => "save-replay",
            HotkeyAction::ToggleReplay => "toggle-replay",
            HotkeyAction::ToggleMicMute => "toggle-mic",
        }
    }

    /// Name shown in the panel (a message of the interface language; LOC-1).
    pub fn label(self) -> localization::Msg {
        localization::Msg::new(match self {
            HotkeyAction::ToggleRecording => "hk.action.toggle-recording",
            HotkeyAction::SaveReplay => "hk.action.save-replay",
            HotkeyAction::ToggleReplay => "hk.action.toggle-replay",
            HotkeyAction::ToggleMicMute => "hk.action.toggle-mic",
        })
    }

    /// Whether the function exists in the product. Only an implemented action can be enabled, edited or registered.
    pub fn implemented(self) -> bool {
        self.implemented_with(INSTANT_REPLAY_RELEASED)
    }

    /// The same for a given release state of Instant Replay (the configuration and its tests carry the state they were built for).
    pub fn implemented_with(self, replay_released: bool) -> bool {
        match self {
            HotkeyAction::ToggleRecording => true,
            HotkeyAction::SaveReplay | HotkeyAction::ToggleReplay => replay_released,
            HotkeyAction::ToggleMicMute => false,
        }
    }

    /// An action of Instant Replay: added to the settings file after the first format-1 files were written, so a file without its lines is
    /// still a good file (its defaults are used, nothing the user set is lost).
    pub fn is_replay(self) -> bool {
        matches!(self, HotkeyAction::SaveReplay | HotkeyAction::ToggleReplay)
    }

    /// The default combination (a direction approved by the coordinator, Task 035 §3 and Task 048 §2: Ctrl+Shift+F8 Instant Replay on/off, F9 manual
    /// recording, F10 save the last X; the microphone, which does not exist yet, takes F11; not guaranteed to be free).
    pub fn default_binding(self) -> Binding {
        let f = |n: u8| Binding {
            mods: MOD_CONTROL | MOD_SHIFT,
            vk: 0x6F + u16::from(n),
        };
        match self {
            HotkeyAction::ToggleRecording => f(9),
            HotkeyAction::SaveReplay => f(10),
            HotkeyAction::ToggleReplay => f(8),
            HotkeyAction::ToggleMicMute => f(11),
        }
    }

    fn from_key(k: &str) -> Option<HotkeyAction> {
        HotkeyAction::ALL.into_iter().find(|a| a.key() == k)
    }
}

/// The keys a hotkey may use: name and virtual-key code. Keys that type text alone, Esc, Tab, Enter, Space, Backspace and Print Screen are not
/// offered; letters and digits are allowed only with the modifiers checked in [`Binding::problem`].
const KEYS: &[(&str, u16)] = &[
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("Pause", 0x13),
];

/// The name of an allowed key (`None` = not allowed).
pub fn key_name(vk: u16) -> Option<String> {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(u32::from(vk)).map(String::from),
        0x70..=0x87 => Some(format!("F{}", vk - 0x6F)),
        _ => KEYS
            .iter()
            .find(|(_, v)| *v == vk)
            .map(|(n, _)| (*n).to_string()),
    }
}

fn key_from_name(n: &str) -> Option<u16> {
    let up = n.to_ascii_uppercase();
    if up.len() == 1 {
        let c = up.as_bytes()[0];
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(u16::from(c));
        }
    }
    if let Some(num) = up.strip_prefix('F')
        && let Ok(v) = num.parse::<u16>()
        && (1..=24).contains(&v)
    {
        return Some(0x6F + v);
    }
    KEYS.iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(n))
        .map(|(_, v)| *v)
}

/// Whether the key types a character (letter or digit).
fn is_char_key(vk: u16) -> bool {
    matches!(vk, 0x30..=0x39 | 0x41..=0x5A)
}

/// One key combination: `MOD_*` flags (without `MOD_NOREPEAT`) and a virtual-key code from the allowlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Binding {
    pub mods: u32,
    pub vk: u16,
}

/// Why a combination cannot be used (checked before any registration).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingProblem {
    UnknownKey,
    NoModifier,
    WindowsKey,
    F12,
    /// The message key of what the system reserves the combination for.
    SystemReserved(&'static str),
    AltGr,
    TooCommon,
    /// The message key of the local shortcut of MomentForge.
    LocalShortcut(&'static str),
}

impl BindingProblem {
    /// The reason (a message of the interface language; the validation itself does not depend on the language - LOC-1).
    pub fn msg(&self) -> localization::Msg {
        use localization::Msg;
        match self {
            BindingProblem::UnknownKey => Msg::new("hk.problem.unknown-key"),
            BindingProblem::NoModifier => Msg::new("hk.problem.no-modifier"),
            BindingProblem::WindowsKey => Msg::new("hk.problem.windows-key"),
            BindingProblem::F12 => Msg::new("hk.problem.f12"),
            BindingProblem::SystemReserved(what) => {
                Msg::new("hk.problem.system-reserved").sub("what", Msg::new(what))
            }
            BindingProblem::AltGr => Msg::new("hk.problem.altgr"),
            BindingProblem::TooCommon => Msg::new("hk.problem.too-common"),
            BindingProblem::LocalShortcut(what) => {
                Msg::new("hk.problem.local-shortcut").sub("what", Msg::new(what))
            }
        }
    }
}

/// Local shortcuts of MomentForge that have a modifier (shortcuts without Ctrl/Alt cannot collide: a global hotkey always has Ctrl or Alt).
/// A registered global hotkey would take these keys away from MomentForge itself.
const LOCAL_SHORTCUTS: &[(u32, u16, &str)] = &[
    (MOD_CONTROL, 0x5A, "hk.local.undo"),
    (MOD_CONTROL, 0x59, "hk.local.redo-y"),
    (MOD_CONTROL | MOD_SHIFT, 0x5A, "hk.local.redo-shift-z"),
    (MOD_CONTROL, 0x41, "hk.local.select-all"),
];

impl Binding {
    /// Why this combination cannot be used (`None` = it can be tried; the system may still refuse it).
    pub fn problem(&self) -> Option<BindingProblem> {
        if key_name(self.vk).is_none() {
            return Some(BindingProblem::UnknownKey);
        }
        if self.mods & MOD_WIN != 0 {
            return Some(BindingProblem::WindowsKey);
        }
        if self.mods & !(MOD_ALT | MOD_CONTROL | MOD_SHIFT) != 0 {
            return Some(BindingProblem::UnknownKey);
        }
        let ctrl = self.mods & MOD_CONTROL != 0;
        let alt = self.mods & MOD_ALT != 0;
        let shift = self.mods & MOD_SHIFT != 0;
        if !ctrl && !alt {
            return Some(BindingProblem::NoModifier);
        }
        if self.vk == 0x7B {
            return Some(BindingProblem::F12);
        }
        if alt && !ctrl && !shift && self.vk == 0x73 {
            return Some(BindingProblem::SystemReserved("hk.reserved.alt-f4"));
        }
        if ctrl && alt && self.vk == 0x2E {
            return Some(BindingProblem::SystemReserved(
                "hk.reserved.ctrl-alt-delete",
            ));
        }
        if let Some((_, _, what)) = LOCAL_SHORTCUTS
            .iter()
            .find(|(m, v, _)| *m == self.mods && *v == self.vk)
        {
            return Some(BindingProblem::LocalShortcut(what));
        }
        if is_char_key(self.vk) {
            if ctrl && alt {
                return Some(BindingProblem::AltGr);
            }
            if !shift {
                return Some(BindingProblem::TooCommon);
            }
        }
        None
    }

    /// Parses `Ctrl+Shift+F9` (case-insensitive; modifiers in any order, each at most once, exactly one key).
    pub fn parse(s: &str) -> Option<Binding> {
        let mut mods = 0;
        let mut vk = None;
        for part in s.split('+') {
            let p = part.trim();
            let m = match p.to_ascii_lowercase().as_str() {
                "ctrl" => MOD_CONTROL,
                "alt" => MOD_ALT,
                "shift" => MOD_SHIFT,
                "win" => MOD_WIN,
                _ => 0,
            };
            if m != 0 {
                if mods & m != 0 {
                    return None;
                }
                mods |= m;
            } else {
                if vk.is_some() {
                    return None;
                }
                vk = Some(key_from_name(p)?);
            }
        }
        Some(Binding { mods, vk: vk? })
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (m, n) in [
            (MOD_CONTROL, "Ctrl"),
            (MOD_ALT, "Alt"),
            (MOD_SHIFT, "Shift"),
            (MOD_WIN, "Win"),
        ] {
            if self.mods & m != 0 {
                write!(f, "{n}+")?;
            }
        }
        match key_name(self.vk) {
            Some(k) => write!(f, "{k}"),
            None => write!(f, "VK{:#04X}", self.vk),
        }
    }
}

/// The settings of one implemented action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionConfig {
    pub action: HotkeyAction,
    pub binding: Option<Binding>,
    pub enabled: bool,
}

/// The wanted hotkey configuration (what the user asked for; what is really registered is reported by the registrar).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyConfig {
    /// Whether the actions of Instant Replay are part of this configuration (`INSTANT_REPLAY_RELEASED`; tests build both).
    pub replay: bool,
    /// The master switch of all configurable global hotkeys.
    pub master: bool,
    /// One entry per implemented action, in [`HotkeyAction::ALL`] order.
    pub actions: Vec<ActionConfig>,
}

impl Default for HotkeyConfig {
    /// First start: every implemented action has its default combination and its own switch on, but the master switch is OFF — the user
    /// switches global hotkeys on consciously (Task 035 §3).
    fn default() -> Self {
        Self::default_for(INSTANT_REPLAY_RELEASED)
    }
}

impl HotkeyConfig {
    /// The first-start configuration for a given release state of Instant Replay.
    pub fn default_for(replay_released: bool) -> Self {
        HotkeyConfig {
            replay: replay_released,
            master: false,
            actions: HotkeyAction::ALL
                .into_iter()
                .filter(|a| a.implemented_with(replay_released))
                .map(|a| ActionConfig {
                    action: a,
                    binding: Some(a.default_binding()),
                    enabled: true,
                })
                .collect(),
        }
    }
}

/// Why an action of the configuration is not registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inactive {
    MasterOff,
    Disabled,
    NoBinding,
    Invalid(BindingProblem),
    /// The same combination is assigned to another action (both are left out: no silent winner).
    Duplicate(HotkeyAction),
}

impl HotkeyConfig {
    pub fn get(&self, a: HotkeyAction) -> Option<&ActionConfig> {
        self.actions.iter().find(|c| c.action == a)
    }

    pub fn get_mut(&mut self, a: HotkeyAction) -> Option<&mut ActionConfig> {
        self.actions.iter_mut().find(|c| c.action == a)
    }

    /// Why the action would not be registered with this configuration (`None` = it is wanted).
    pub fn inactive_reason(&self, a: HotkeyAction) -> Option<Inactive> {
        let c = self.get(a)?;
        let Some(b) = c.binding else {
            return Some(Inactive::NoBinding);
        };
        if let Some(p) = b.problem() {
            return Some(Inactive::Invalid(p));
        }
        if let Some(other) = self
            .actions
            .iter()
            .find(|o| o.action != a && o.binding == Some(b))
        {
            return Some(Inactive::Duplicate(other.action));
        }
        if !c.enabled {
            return Some(Inactive::Disabled);
        }
        if !self.master {
            return Some(Inactive::MasterOff);
        }
        None
    }

    /// What should be registered now: the master switch on, the action implemented and enabled, a valid combination used by no other action.
    pub fn wanted(&self) -> Vec<(HotkeyAction, Binding)> {
        self.actions
            .iter()
            .filter(|c| {
                c.action.implemented_with(self.replay) && self.inactive_reason(c.action).is_none()
            })
            .filter_map(|c| c.binding.map(|b| (c.action, b)))
            .collect()
    }

    /// The future action whose default combination equals `b` (a warning only: that function does not exist yet).
    pub fn reserved_for_future(b: Binding) -> Option<HotkeyAction> {
        HotkeyAction::ALL
            .into_iter()
            .find(|a| !a.implemented() && a.default_binding() == b)
    }

    /// The text of the settings file.
    pub fn encode(&self) -> String {
        let mut s = String::from("# MomentForge — global hotkeys\n");
        s.push_str(&format!("format={FORMAT}\n"));
        s.push_str(&format!("master={}\n", on_off(self.master)));
        for c in &self.actions {
            let b = c.binding.map(|b| b.to_string()).unwrap_or_default();
            s.push_str(&format!("{}.binding={b}\n", c.action.key()));
            s.push_str(&format!(
                "{}.enabled={}\n",
                c.action.key(),
                on_off(c.enabled)
            ));
        }
        s
    }

    /// Reads the text of the settings file. Strict: an unknown key, a repeated key, a bad value, a combination that may not be used or a missing
    /// line makes the whole file damaged (the caller then uses the defaults with the master switch OFF).
    pub fn decode(text: &str) -> Result<HotkeyConfig, LoadProblem> {
        Self::decode_for(text, INSTANT_REPLAY_RELEASED)
    }

    /// [`HotkeyConfig::decode`] for a given release state of Instant Replay. A file written before the Instant Replay actions existed (no lines of
    /// theirs) is a good file: those actions get their defaults, except that a default never takes a combination the file already assigns.
    pub fn decode_for(text: &str, replay_released: bool) -> Result<HotkeyConfig, LoadProblem> {
        let mut seen: Vec<String> = Vec::new();
        let mut format = None;
        let mut master = None;
        let mut cfg = HotkeyConfig::default_for(replay_released);
        let mut set_binding = vec![false; cfg.actions.len()];
        let mut set_enabled = vec![false; cfg.actions.len()];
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
            if seen.iter().any(|s| s == k) {
                return Err(bad("repeated-key"));
            }
            seen.push(k.to_string());
            match k {
                "format" => {
                    let n: u32 = v.parse().map_err(|_| bad("bad-format-number"))?;
                    if n != FORMAT {
                        return Err(LoadProblem::Unsupported(n));
                    }
                    format = Some(n);
                }
                "master" => master = Some(parse_on_off(v).ok_or_else(|| bad("expected-on-off"))?),
                _ => {
                    let Some((a, field)) = k.split_once('.') else {
                        return Err(bad("unknown-key"));
                    };
                    let action = HotkeyAction::from_key(a).ok_or_else(|| bad("unknown-action"))?;
                    let Some(i) = cfg.actions.iter().position(|c| c.action == action) else {
                        return Err(bad("action-not-available"));
                    };
                    match field {
                        "binding" => {
                            cfg.actions[i].binding = if v.is_empty() {
                                None
                            } else {
                                let b = Binding::parse(v).ok_or_else(|| bad("bad-combination"))?;
                                if b.problem().is_some() {
                                    return Err(bad("combination-not-allowed"));
                                }
                                Some(b)
                            };
                            set_binding[i] = true;
                        }
                        "enabled" => {
                            cfg.actions[i].enabled =
                                parse_on_off(v).ok_or_else(|| bad("expected-on-off"))?;
                            set_enabled[i] = true;
                        }
                        _ => return Err(bad("unknown-field")),
                    }
                }
            }
        }
        if format.is_none() {
            return Err(LoadProblem::Damaged("missing-format-line".into()));
        }
        let Some(master) = master else {
            return Err(LoadProblem::Damaged("missing-master-line".into()));
        };
        let mut added_later = Vec::new();
        for (i, c) in cfg.actions.iter().enumerate() {
            match (set_binding[i], set_enabled[i]) {
                (true, true) => {}
                (false, false) if c.action.is_replay() => added_later.push(i),
                _ if c.action.is_replay() => {
                    return Err(LoadProblem::Damaged("incomplete-action-settings".into()));
                }
                _ => return Err(LoadProblem::Damaged("missing-action-settings".into())),
            }
        }
        cfg.master = master;
        for i in added_later {
            let default = cfg.actions[i].binding;
            if cfg
                .actions
                .iter()
                .enumerate()
                .any(|(j, o)| j != i && o.binding == default)
            {
                // the user's combination wins: the new action starts without one (shown as such) instead of silencing an existing hotkey
                cfg.actions[i].binding = None;
            }
        }
        Ok(cfg)
    }
}

fn on_off(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

fn parse_on_off(v: &str) -> Option<bool> {
    match v {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

/// Why the settings file was not used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadProblem {
    Damaged(String),
    /// A newer (or unknown) format: the file is not overwritten until the user restores the defaults.
    Unsupported(u32),
    Unreadable(String),
}

/// The result of reading the settings file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    Missing,
    Loaded,
    Problem(LoadProblem),
}

/// Reads the settings. Never fails: a missing, damaged, unsupported or unreadable file gives the defaults, whose master switch is OFF.
pub fn load(path: &Path) -> (HotkeyConfig, LoadStatus) {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (HotkeyConfig::default(), LoadStatus::Missing);
        }
        Err(e) => {
            return (
                HotkeyConfig::default(),
                LoadStatus::Problem(LoadProblem::Unreadable(e.kind().to_string())),
            );
        }
        Ok(m) if m.len() > MAX_FILE_BYTES => {
            return (
                HotkeyConfig::default(),
                LoadStatus::Problem(LoadProblem::Damaged("file-too-large".into())),
            );
        }
        Ok(_) => {}
    }
    let text = match std::fs::read(path).map(String::from_utf8) {
        Ok(Ok(t)) => t,
        Ok(Err(_)) => {
            return (
                HotkeyConfig::default(),
                LoadStatus::Problem(LoadProblem::Damaged("not-utf8".into())),
            );
        }
        Err(e) => {
            return (
                HotkeyConfig::default(),
                LoadStatus::Problem(LoadProblem::Unreadable(e.kind().to_string())),
            );
        }
    };
    match HotkeyConfig::decode(&text) {
        Ok(c) => (c, LoadStatus::Loaded),
        Err(p) => {
            // never enabled implicitly by a file that could not be read as written
            (
                HotkeyConfig {
                    master: false,
                    ..HotkeyConfig::default()
                },
                LoadStatus::Problem(p),
            )
        }
    }
}

/// Writes the settings atomically: a temporary file in the same folder, flushed to disk, then renamed over the old file (a crash leaves either
/// the old or the new file, never a half-written one).
pub fn save(path: &Path, cfg: &HotkeyConfig) -> std::io::Result<()> {
    use std::io::Write as _;
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("no parent folder"))?;
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("txt.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(cfg.encode().as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

// ------------------------------------------------------------------------------------------------------------------------------------------------
// Reconciling wanted registrations with the system
// ------------------------------------------------------------------------------------------------------------------------------------------------

/// The two system operations the registrar needs. Both run on the thread that owns the registrar (the system requires it).
pub trait HotkeySys {
    /// `RegisterHotKey(NULL, id, mods | MOD_NOREPEAT, vk)`; `Err(GetLastError)`.
    fn register(&mut self, id: u16, mods: u32, vk: u16) -> Result<(), u32>;
    /// `UnregisterHotKey(NULL, id)`; `Err(GetLastError)`.
    fn unregister(&mut self, id: u16) -> Result<(), u32>;
}

/// What happened to one wanted registration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegOutcome {
    Registered {
        id: u16,
    },
    /// The system refused the combination (`code` from `GetLastError`, 1409 = already registered by someone).
    Failed {
        code: u32,
    },
    /// The new combination was refused; the previous one stays registered and active.
    ChangeFailed {
        code: u32,
        kept: Binding,
    },
}

/// A registration whose release the system did not confirm: it is disarmed (never triggers) and released again at the next chance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseFailure {
    pub action: HotkeyAction,
    pub binding: Binding,
    pub id: u16,
    pub code: u32,
}

/// The result of one reconciliation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ApplyReport {
    pub results: Vec<(HotkeyAction, Binding, RegOutcome)>,
    /// Every registration still waiting for a confirmed release (after this reconciliation).
    pub unreleased: Vec<ReleaseFailure>,
}

#[derive(Debug, Clone)]
struct Active {
    action: HotkeyAction,
    binding: Binding,
    id: u16,
}

/// Reconciles the wanted registrations with the system; owns every id it registered.
#[derive(Debug)]
pub struct Registrar<S: HotkeySys> {
    sys: S,
    armed: Vec<Active>,
    disarmed: Vec<ReleaseFailure>,
    next_id: u16,
    /// `WM_HOTKEY` that matched no armed registration (stale id, released or disarmed entry, other keys in `lParam`).
    pub stale: u64,
}

impl<S: HotkeySys> Registrar<S> {
    pub fn new(sys: S) -> Self {
        Registrar {
            sys,
            armed: Vec::new(),
            disarmed: Vec::new(),
            next_id: 1,
            stale: 0,
        }
    }

    #[cfg(test)]
    pub fn sys(&self) -> &S {
        &self.sys
    }

    /// A fresh id: never one in use (armed or waiting for release); ids are not reused until the counter wraps after 0xBFFF registrations.
    fn alloc_id(&mut self) -> u16 {
        loop {
            let id = self.next_id;
            self.next_id = if self.next_id >= MAX_ID {
                1
            } else {
                self.next_id + 1
            };
            let used =
                self.armed.iter().any(|a| a.id == id) || self.disarmed.iter().any(|d| d.id == id);
            if !used {
                return id;
            }
        }
    }

    fn release(&mut self, a: Active) {
        if let Err(code) = self.sys.unregister(a.id) {
            self.disarmed.push(ReleaseFailure {
                action: a.action,
                binding: a.binding,
                id: a.id,
                code,
            });
        }
    }

    fn retry_releases(&mut self) {
        let pending = std::mem::take(&mut self.disarmed);
        for d in pending {
            if let Err(code) = self.sys.unregister(d.id) {
                self.disarmed.push(ReleaseFailure { code, ..d });
            }
        }
    }

    /// Makes the registrations equal to `wanted` (at most one combination per action; the configuration guarantees no duplicates).
    pub fn apply(&mut self, wanted: &[(HotkeyAction, Binding)]) -> ApplyReport {
        self.retry_releases();
        // 1. actions no longer wanted are released first
        let (keep, drop): (Vec<Active>, Vec<Active>) = std::mem::take(&mut self.armed)
            .into_iter()
            .partition(|a| wanted.iter().any(|(w, _)| *w == a.action));
        self.armed = keep;
        for a in drop {
            self.release(a);
        }
        // 2. wanted actions: unchanged, changed (new first, then release the old) or new
        let mut results = Vec::new();
        for &(action, binding) in wanted {
            let current = self.armed.iter().position(|a| a.action == action);
            match current {
                Some(i) if self.armed[i].binding == binding => {
                    results.push((
                        action,
                        binding,
                        RegOutcome::Registered {
                            id: self.armed[i].id,
                        },
                    ));
                }
                Some(i) => {
                    let id = self.alloc_id();
                    match self.sys.register(id, binding.mods, binding.vk) {
                        Ok(()) => {
                            let old = std::mem::replace(
                                &mut self.armed[i],
                                Active {
                                    action,
                                    binding,
                                    id,
                                },
                            );
                            self.release(old);
                            results.push((action, binding, RegOutcome::Registered { id }));
                        }
                        Err(code) => {
                            let kept = self.armed[i].binding;
                            results.push((
                                action,
                                binding,
                                RegOutcome::ChangeFailed { code, kept },
                            ));
                        }
                    }
                }
                None => {
                    let id = self.alloc_id();
                    match self.sys.register(id, binding.mods, binding.vk) {
                        Ok(()) => {
                            self.armed.push(Active {
                                action,
                                binding,
                                id,
                            });
                            results.push((action, binding, RegOutcome::Registered { id }));
                        }
                        Err(code) => results.push((action, binding, RegOutcome::Failed { code })),
                    }
                }
            }
        }
        ApplyReport {
            results,
            unreleased: self.disarmed.clone(),
        }
    }

    /// A `WM_HOTKEY` (`wParam` = id, `lParam` low word = modifiers, high word = key): the action, only for an ARMED registration whose
    /// modifiers and key match. Everything else is counted as stale and ignored.
    pub fn on_hotkey(&mut self, id: usize, lparam: isize) -> Option<(HotkeyAction, Binding)> {
        let mods =
            (lparam as usize & 0xFFFF) as u32 & (MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN);
        let vk = ((lparam as usize >> 16) & 0xFFFF) as u16;
        let hit = self
            .armed
            .iter()
            .find(|a| usize::from(a.id) == id && a.binding.mods == mods && a.binding.vk == vk)
            .map(|a| (a.action, a.binding));
        if hit.is_none() {
            self.stale += 1;
        }
        hit
    }

    /// Releases everything (closing, master switch off). Returns the registrations whose release was not confirmed.
    pub fn release_all(&mut self) -> Vec<ReleaseFailure> {
        self.retry_releases();
        for a in std::mem::take(&mut self.armed) {
            self.release(a);
        }
        self.disarmed.clone()
    }

    /// Ids registered now (armed) — tests.
    #[cfg(test)]
    pub fn armed_ids(&self) -> Vec<(HotkeyAction, u16)> {
        self.armed.iter().map(|a| (a.action, a.id)).collect()
    }
}

/// `lParam` of a `WM_HOTKEY` for a combination (used when a test posts the message to its own registrar thread).
pub fn hotkey_lparam(b: Binding) -> isize {
    ((usize::from(b.vk) << 16) | (b.mods as usize & 0xFFFF)) as isize
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    /// A fake system: a "global" table of taken combinations shared by any number of fake processes, failure injection.
    #[derive(Debug, Default)]
    struct FakeSys {
        mine: HashMap<u16, (u32, u16)>,
        taken_by_others: HashSet<(u32, u16)>,
        fail_unregister: HashSet<u16>,
        log: Vec<String>,
    }

    impl HotkeySys for FakeSys {
        fn register(&mut self, id: u16, mods: u32, vk: u16) -> Result<(), u32> {
            self.log.push(format!("reg {id}"));
            let k = (mods, vk);
            if self.taken_by_others.contains(&k) || self.mine.values().any(|v| *v == k) {
                return Err(ERROR_HOTKEY_ALREADY_REGISTERED);
            }
            // the documented trap: the same id again keeps the old hotkey as well — the registrar must never do this
            assert!(
                !self.mine.contains_key(&id),
                "id {id} registered twice without release"
            );
            self.mine.insert(id, k);
            Ok(())
        }
        fn unregister(&mut self, id: u16) -> Result<(), u32> {
            self.log.push(format!("unreg {id}"));
            if self.fail_unregister.contains(&id) {
                return Err(5);
            }
            self.mine
                .remove(&id)
                .map(|_| ())
                .ok_or(ERROR_HOTKEY_NOT_REGISTERED)
        }
    }

    fn b(s: &str) -> Binding {
        Binding::parse(s).expect("binding")
    }
    const T: HotkeyAction = HotkeyAction::ToggleRecording;

    #[test]
    fn bindings_parse_print_and_round_trip() {
        let x = b("ctrl+shift+f9");
        assert_eq!(x, HotkeyAction::ToggleRecording.default_binding());
        assert_eq!(x.to_string(), "Ctrl+Shift+F9");
        assert_eq!(b("Shift + Ctrl + PageUp").to_string(), "Ctrl+Shift+PageUp");
        assert_eq!(b("Ctrl+Alt+Shift+F23").vk, 0x86);
        for bad in [
            "",
            "Ctrl+",
            "Ctrl+Ctrl+F9",
            "Ctrl+F9+F10",
            "Ctrl+F25",
            "Ctrl+Space",
            "Ctrl+Esc",
            "Ctrl+Ą",
            "Hyper+F9",
        ] {
            assert_eq!(Binding::parse(bad), None, "{bad}");
        }
        for k in 1..=24u16 {
            let s = format!("Ctrl+F{k}");
            assert_eq!(b(&s).to_string(), s);
        }
    }

    #[test]
    fn reserved_altgr_common_and_local_combinations_are_refused() {
        let p = |s: &str| b(s).problem();
        assert_eq!(p("Ctrl+Shift+F9"), None);
        assert_eq!(p("Alt+Shift+F10"), None);
        assert_eq!(
            p("Ctrl+Alt+F9"),
            None,
            "Ctrl+Alt with a function key is not AltGr text"
        );
        assert_eq!(p("Ctrl+Shift+R"), None);
        assert_eq!(p("F9"), Some(BindingProblem::NoModifier));
        assert_eq!(p("Shift+F9"), Some(BindingProblem::NoModifier));
        assert_eq!(p("Win+Ctrl+F9"), Some(BindingProblem::WindowsKey));
        assert_eq!(p("Ctrl+Shift+F12"), Some(BindingProblem::F12));
        assert!(matches!(
            p("Alt+F4"),
            Some(BindingProblem::SystemReserved(_))
        ));
        assert!(matches!(
            p("Ctrl+Alt+Delete"),
            Some(BindingProblem::SystemReserved(_))
        ));
        for altgr in ["Ctrl+Alt+A", "Ctrl+Alt+L", "Ctrl+Alt+Shift+E", "Ctrl+Alt+4"] {
            assert_eq!(p(altgr), Some(BindingProblem::AltGr), "{altgr}");
        }
        for common in ["Ctrl+C", "Alt+F", "Ctrl+1"] {
            assert_eq!(p(common), Some(BindingProblem::TooCommon), "{common}");
        }
        assert!(matches!(
            p("Ctrl+Shift+Z"),
            Some(BindingProblem::LocalShortcut(_))
        ));
        assert!(matches!(
            p("Ctrl+Z"),
            Some(BindingProblem::LocalShortcut(_))
        ));
        assert!(matches!(
            p("Ctrl+A"),
            Some(BindingProblem::LocalShortcut(_))
        ));
        assert_eq!(
            Binding {
                mods: MOD_CONTROL,
                vk: 0x20
            }
            .problem(),
            Some(BindingProblem::UnknownKey)
        );
        assert_eq!(
            Binding {
                mods: MOD_CONTROL | 0x10,
                vk: 0x78
            }
            .problem(),
            Some(BindingProblem::UnknownKey)
        );
    }

    #[test]
    fn first_start_has_defaults_but_the_master_switch_off() {
        let c = HotkeyConfig::default();
        assert!(!c.master);
        assert_eq!(
            c.actions.len(),
            1,
            "only implemented actions are configurable"
        );
        assert_eq!(c.get(T).and_then(|a| a.binding), Some(b("Ctrl+Shift+F9")));
        assert!(
            c.wanted().is_empty(),
            "nothing is registered without the user switching hotkeys on"
        );
        assert_eq!(c.inactive_reason(T), Some(Inactive::MasterOff));
        for a in HotkeyAction::ALL {
            assert_eq!(a.implemented(), a == T);
        }
        assert_eq!(
            HotkeyConfig::reserved_for_future(b("Ctrl+Shift+F10")),
            Some(HotkeyAction::SaveReplay)
        );
        assert_eq!(HotkeyConfig::reserved_for_future(b("Ctrl+Shift+F9")), None);
    }

    #[test]
    fn the_master_switch_keeps_assignments_and_individual_switches() {
        let mut c = HotkeyConfig {
            master: true,
            ..HotkeyConfig::default()
        };
        c.get_mut(T).expect("t").binding = Some(b("Alt+Shift+F7"));
        assert_eq!(c.wanted(), vec![(T, b("Alt+Shift+F7"))]);
        c.master = false;
        assert!(c.wanted().is_empty());
        assert_eq!(c.get(T).expect("t").binding, Some(b("Alt+Shift+F7")));
        assert!(c.get(T).expect("t").enabled);
        c.master = true;
        assert_eq!(
            c.wanted(),
            vec![(T, b("Alt+Shift+F7"))],
            "re-enabled without losing the assignment"
        );
        c.get_mut(T).expect("t").enabled = false;
        assert!(c.wanted().is_empty());
        assert_eq!(c.inactive_reason(T), Some(Inactive::Disabled));
        c.get_mut(T).expect("t").enabled = true;
        c.get_mut(T).expect("t").binding = None;
        assert_eq!(c.inactive_reason(T), Some(Inactive::NoBinding));
    }

    #[test]
    fn duplicate_combinations_inside_the_configuration_register_neither() {
        // a configuration with two actions (future actions are not configurable yet; the rule is general)
        let mut c = HotkeyConfig {
            master: true,
            ..HotkeyConfig::default()
        };
        c.actions.push(ActionConfig {
            action: HotkeyAction::SaveReplay,
            binding: Some(b("Ctrl+Shift+F9")),
            enabled: true,
        });
        assert_eq!(
            c.inactive_reason(T),
            Some(Inactive::Duplicate(HotkeyAction::SaveReplay))
        );
        assert_eq!(
            c.inactive_reason(HotkeyAction::SaveReplay),
            Some(Inactive::Duplicate(T))
        );
        assert!(c.wanted().is_empty());
        // an unimplemented action is never wanted even when its combination is unique
        c.actions[1].binding = Some(b("Ctrl+Shift+F10"));
        assert_eq!(c.wanted(), vec![(T, b("Ctrl+Shift+F9"))]);
    }

    #[test]
    fn the_settings_file_round_trips_and_damage_never_enables_hotkeys() {
        let mut c = HotkeyConfig {
            master: true,
            ..HotkeyConfig::default()
        };
        c.get_mut(T).expect("t").binding = Some(b("Ctrl+Alt+Shift+F23"));
        let text = c.encode();
        assert_eq!(HotkeyConfig::decode(&text), Ok(c.clone()));
        let empty = text.replace(
            "toggle-recording.binding=Ctrl+Alt+Shift+F23",
            "toggle-recording.binding=",
        );
        assert_eq!(
            HotkeyConfig::decode(&empty)
                .expect("ok")
                .get(T)
                .expect("t")
                .binding,
            None
        );
        let damaged = [
            text.replace("master=on", "master=yes"),
            text.replace("master=on\n", ""),
            text.replace("format=1\n", ""),
            format!("{text}master=on\n"),
            format!("{text}unknown=1\n"),
            format!("{text}save-replay.binding=Ctrl+Shift+F10\n"),
            text.replace("Ctrl+Alt+Shift+F23", "Win+F9"),
            text.replace("Ctrl+Alt+Shift+F23", "Ctrl+Alt+A"),
            text.replace("Ctrl+Alt+Shift+F23", "Ctrl+Nope"),
            text.replace("toggle-recording.enabled=on\n", ""),
            text.replace("format=1", "format=x"),
            "garbage".to_string(),
        ];
        for d in &damaged {
            assert!(
                matches!(HotkeyConfig::decode(d), Err(LoadProblem::Damaged(_))),
                "{d}"
            );
        }
        assert_eq!(
            HotkeyConfig::decode(&text.replace("format=1", "format=2")),
            Err(LoadProblem::Unsupported(2))
        );
    }

    #[test]
    fn instant_replay_actions_join_the_configuration_only_when_released() {
        // the product today: Instant Replay is not released, its hotkeys do not exist
        assert!(!std::hint::black_box(INSTANT_REPLAY_RELEASED));
        let c = HotkeyConfig::default();
        assert!(!c.replay);
        assert!(c.get(HotkeyAction::ToggleReplay).is_none());
        assert!(c.get(HotkeyAction::SaveReplay).is_none());
        // a configuration built for a released Instant Replay: the three approved defaults, master switch OFF
        let c = HotkeyConfig::default_for(true);
        let actions: Vec<_> = c.actions.iter().map(|a| a.action).collect();
        assert_eq!(
            actions,
            vec![T, HotkeyAction::SaveReplay, HotkeyAction::ToggleReplay]
        );
        let bound = |a| c.get(a).and_then(|x| x.binding);
        assert_eq!(bound(T), Some(b("Ctrl+Shift+F9")));
        assert_eq!(bound(HotkeyAction::SaveReplay), Some(b("Ctrl+Shift+F10")));
        assert_eq!(bound(HotkeyAction::ToggleReplay), Some(b("Ctrl+Shift+F8")));
        assert_eq!(
            HotkeyAction::ToggleMicMute.default_binding(),
            b("Ctrl+Shift+F11")
        );
        assert!(!c.master && c.wanted().is_empty());
        let on = HotkeyConfig {
            master: true,
            ..c.clone()
        };
        assert_eq!(on.wanted().len(), 3);
    }

    #[test]
    fn each_replay_hotkey_can_be_disabled_changed_and_conflicts_are_found() {
        let (save, toggle) = (HotkeyAction::SaveReplay, HotkeyAction::ToggleReplay);
        let mut c = HotkeyConfig {
            master: true,
            ..HotkeyConfig::default_for(true)
        };
        c.get_mut(toggle).expect("x").enabled = false;
        assert_eq!(c.inactive_reason(toggle), Some(Inactive::Disabled));
        assert_eq!(c.wanted().len(), 2);
        c.get_mut(toggle).expect("x").enabled = true;
        // a conflict leaves out both actions: no silent winner
        c.get_mut(save).expect("x").binding = Some(b("Ctrl+Shift+F9"));
        assert_eq!(c.inactive_reason(save), Some(Inactive::Duplicate(T)));
        assert_eq!(c.inactive_reason(T), Some(Inactive::Duplicate(save)));
        assert_eq!(c.wanted(), vec![(toggle, b("Ctrl+Shift+F8"))]);
        // a combination that may not be used is not registered
        c.get_mut(save).expect("x").binding = Some(Binding {
            mods: MOD_CONTROL,
            vk: 0x20,
        });
        assert!(matches!(
            c.inactive_reason(save),
            Some(Inactive::Invalid(_))
        ));
        // the master switch stops all of them and keeps the assignments
        c.get_mut(save).expect("x").binding = Some(b("Ctrl+Alt+F10"));
        assert_eq!(c.wanted().len(), 3);
        c.master = false;
        assert!(c.wanted().is_empty());
        assert_eq!(c.get(save).and_then(|x| x.binding), Some(b("Ctrl+Alt+F10")));
    }

    #[test]
    fn a_settings_file_from_before_instant_replay_keeps_everything_the_user_set() {
        let mut old = HotkeyConfig {
            master: true,
            ..HotkeyConfig::default()
        };
        old.get_mut(T).expect("t").binding = Some(b("Ctrl+Alt+Shift+F23"));
        old.get_mut(T).expect("t").enabled = false;
        let text = old.encode();
        assert!(!text.contains("replay"), "a file written by this version");
        let c = HotkeyConfig::decode_for(&text, true).expect("a good file");
        assert!(c.master);
        assert_eq!(
            c.get(T),
            old.get(T),
            "the binding and the switch of the user"
        );
        assert_eq!(
            c.get(HotkeyAction::ToggleReplay).and_then(|a| a.binding),
            Some(b("Ctrl+Shift+F8"))
        );
        assert!(c.get(HotkeyAction::ToggleReplay).expect("x").enabled);
        // the user already uses the default of a new action: the user's combination wins and nothing is silenced
        let mut old = HotkeyConfig::default();
        old.get_mut(T).expect("t").binding = Some(b("Ctrl+Shift+F8"));
        let c = HotkeyConfig::decode_for(&old.encode(), true).expect("ok");
        assert_eq!(c.get(T).and_then(|a| a.binding), Some(b("Ctrl+Shift+F8")));
        assert_eq!(
            c.get(HotkeyAction::ToggleReplay).and_then(|a| a.binding),
            None
        );
        let on = HotkeyConfig { master: true, ..c };
        assert_eq!(
            on.wanted(),
            vec![
                (T, b("Ctrl+Shift+F8")),
                (HotkeyAction::SaveReplay, b("Ctrl+Shift+F10"))
            ]
        );
    }

    #[test]
    fn the_file_with_replay_actions_round_trips_and_half_written_settings_are_damaged() {
        let mut c = HotkeyConfig {
            master: true,
            ..HotkeyConfig::default_for(true)
        };
        c.get_mut(HotkeyAction::SaveReplay).expect("x").binding = Some(b("Ctrl+Alt+F10"));
        let text = c.encode();
        assert_eq!(HotkeyConfig::decode_for(&text, true), Ok(c.clone()));
        // one line of an action without the other
        let half = text.replace("toggle-replay.enabled=on\n", "");
        assert!(matches!(
            HotkeyConfig::decode_for(&half, true),
            Err(LoadProblem::Damaged(_))
        ));
        // a build in which Instant Replay is not released does not know these lines: damaged, so the defaults with the master switch OFF
        assert!(matches!(
            HotkeyConfig::decode_for(&text, false),
            Err(LoadProblem::Damaged(_))
        ));
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mf-hotkeys-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("temp dir");
        d
    }

    #[test]
    fn load_and_atomic_save_use_only_the_given_folder() {
        let d = temp_dir("io");
        let p = d.join("settings").join(FILE_NAME);
        let (c, st) = load(&p);
        assert_eq!(st, LoadStatus::Missing);
        assert!(!c.master);
        let mut on = c.clone();
        on.master = true;
        save(&p, &on).expect("save");
        assert!(
            !p.with_extension("txt.tmp").exists(),
            "no temporary file is left"
        );
        assert_eq!(load(&p), (on.clone(), LoadStatus::Loaded));
        // damaged file: defaults with the master switch OFF, whatever the file said
        std::fs::write(
            &p,
            on.encode().replace(
                "toggle-recording.enabled=on",
                "toggle-recording.enabled=maybe",
            ),
        )
        .expect("w");
        let (c, st) = load(&p);
        assert!(matches!(st, LoadStatus::Problem(LoadProblem::Damaged(_))));
        assert!(!c.master);
        // unsupported newer format: defaults, master OFF
        std::fs::write(&p, on.encode().replace("format=1", "format=7")).expect("w");
        let (c, st) = load(&p);
        assert_eq!(st, LoadStatus::Problem(LoadProblem::Unsupported(7)));
        assert!(!c.master);
        // not UTF-8, too large
        std::fs::write(&p, [0xFF, 0xFE, 0x00]).expect("w");
        assert!(matches!(
            load(&p).1,
            LoadStatus::Problem(LoadProblem::Damaged(_))
        ));
        std::fs::write(&p, vec![b'#'; 20_000]).expect("w");
        assert!(matches!(
            load(&p).1,
            LoadStatus::Problem(LoadProblem::Damaged(_))
        ));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn registration_releases_and_reports_real_failures() {
        let mut r = Registrar::new(FakeSys::default());
        let rep = r.apply(&[(T, b("Ctrl+Shift+F9"))]);
        assert_eq!(
            rep.results,
            vec![(T, b("Ctrl+Shift+F9"), RegOutcome::Registered { id: 1 })]
        );
        // the same wanted set again: nothing is touched
        let n = r.sys().log.len();
        r.apply(&[(T, b("Ctrl+Shift+F9"))]);
        assert_eq!(r.sys().log.len(), n);
        // switched off: released
        let rep = r.apply(&[]);
        assert!(rep.results.is_empty() && rep.unreleased.is_empty());
        assert!(r.sys().mine.is_empty());
        // taken by another program: a real failure with its code, never replaced
        r.sys
            .taken_by_others
            .insert((MOD_CONTROL | MOD_SHIFT, 0x78));
        let rep = r.apply(&[(T, b("Ctrl+Shift+F9"))]);
        assert_eq!(
            rep.results[0].2,
            RegOutcome::Failed {
                code: ERROR_HOTKEY_ALREADY_REGISTERED
            }
        );
        assert!(r.armed_ids().is_empty());
    }

    #[test]
    fn a_change_registers_the_new_combination_before_releasing_the_old_one() {
        let mut r = Registrar::new(FakeSys::default());
        r.apply(&[(T, b("Ctrl+Shift+F9"))]);
        let rep = r.apply(&[(T, b("Ctrl+Shift+F7"))]);
        assert_eq!(
            rep.results[0].2,
            RegOutcome::Registered { id: 2 },
            "a fresh id, never the old one again"
        );
        assert_eq!(r.sys().log, vec!["reg 1", "reg 2", "unreg 1"]);
        assert_eq!(r.sys().mine.len(), 1);
        // the new combination is taken: the old one stays registered AND active, the failure is reported
        r.sys
            .taken_by_others
            .insert((MOD_CONTROL | MOD_SHIFT, 0x75));
        let rep = r.apply(&[(T, b("Ctrl+Shift+F6"))]);
        assert_eq!(
            rep.results[0].2,
            RegOutcome::ChangeFailed {
                code: ERROR_HOTKEY_ALREADY_REGISTERED,
                kept: b("Ctrl+Shift+F7")
            }
        );
        assert_eq!(r.armed_ids(), vec![(T, 2)]);
        assert_eq!(
            r.on_hotkey(2, hotkey_lparam(b("Ctrl+Shift+F7"))),
            Some((T, b("Ctrl+Shift+F7")))
        );
    }

    #[test]
    fn stale_queued_events_never_trigger_after_a_change_or_switching_off() {
        let mut r = Registrar::new(FakeSys::default());
        r.apply(&[(T, b("Ctrl+Shift+F9"))]);
        let old = hotkey_lparam(b("Ctrl+Shift+F9"));
        assert_eq!(r.on_hotkey(1, old), Some((T, b("Ctrl+Shift+F9"))));
        r.apply(&[(T, b("Ctrl+Shift+F8"))]);
        assert_eq!(
            r.on_hotkey(1, old),
            None,
            "an event of the released id still in the queue"
        );
        assert_eq!(r.on_hotkey(2, old), None, "the new id with the old keys");
        assert_eq!(
            r.on_hotkey(2, hotkey_lparam(b("Ctrl+Shift+F8"))),
            Some((T, b("Ctrl+Shift+F8")))
        );
        r.apply(&[]);
        assert_eq!(
            r.on_hotkey(2, hotkey_lparam(b("Ctrl+Shift+F8"))),
            None,
            "switched off"
        );
        assert_eq!(r.stale, 3);
        assert_eq!(r.on_hotkey(0xFFFF_FFFF, 0), None);
    }

    #[test]
    fn a_failed_release_is_disarmed_reported_and_retried() {
        let mut r = Registrar::new(FakeSys::default());
        r.apply(&[(T, b("Ctrl+Shift+F9"))]);
        r.sys.fail_unregister.insert(1);
        let rep = r.apply(&[]);
        assert_eq!(rep.unreleased.len(), 1);
        assert_eq!(rep.unreleased[0].code, 5);
        assert_eq!(
            r.on_hotkey(1, hotkey_lparam(b("Ctrl+Shift+F9"))),
            None,
            "a disarmed entry never triggers"
        );
        // the id of an unconfirmed release is never handed out again
        let rep = r.apply(&[(T, b("Ctrl+Shift+F7"))]);
        assert_eq!(rep.results[0].2, RegOutcome::Registered { id: 2 });
        assert_eq!(
            rep.unreleased.len(),
            1,
            "still not released, still reported"
        );
        r.sys.fail_unregister.clear();
        let rep = r.apply(&[(T, b("Ctrl+Shift+F7"))]);
        assert!(rep.unreleased.is_empty(), "released at the next chance");
        assert!(r.release_all().is_empty());
        assert!(r.sys().mine.is_empty());
    }

    #[test]
    fn a_change_whose_old_release_fails_keeps_the_new_one_and_reports_the_old() {
        let mut r = Registrar::new(FakeSys::default());
        r.apply(&[(T, b("Ctrl+Shift+F9"))]);
        r.sys.fail_unregister.insert(1);
        let rep = r.apply(&[(T, b("Ctrl+Shift+F7"))]);
        assert_eq!(rep.results[0].2, RegOutcome::Registered { id: 2 });
        assert_eq!(rep.unreleased.len(), 1);
        assert_eq!(rep.unreleased[0].binding, b("Ctrl+Shift+F9"));
        assert_eq!(r.on_hotkey(1, hotkey_lparam(b("Ctrl+Shift+F9"))), None);
        let left = r.release_all();
        assert_eq!(left.len(), 1, "closing reports what could not be released");
    }

    #[test]
    fn many_on_off_cycles_leave_nothing_registered_and_ids_wrap_without_reuse_of_live_ones() {
        let mut r = Registrar::new(FakeSys::default());
        for i in 0..1000 {
            let k = if i % 2 == 0 {
                "Ctrl+Shift+F9"
            } else {
                "Alt+Shift+F9"
            };
            let rep = r.apply(&[(T, b(k))]);
            assert!(matches!(rep.results[0].2, RegOutcome::Registered { .. }));
            if i % 3 == 0 {
                r.apply(&[]);
            }
            assert!(r.sys().mine.len() <= 1);
        }
        assert!(r.release_all().is_empty());
        assert!(r.sys().mine.is_empty());
        // wrap-around: ids stay in 1..=0xBFFF and skip the live one
        r.next_id = MAX_ID;
        r.apply(&[(T, b("Ctrl+Shift+F9"))]);
        assert_eq!(r.armed_ids(), vec![(T, MAX_ID)]);
        r.next_id = MAX_ID;
        r.apply(&[(T, b("Ctrl+Shift+F8"))]);
        assert_eq!(
            r.armed_ids(),
            vec![(T, 1)],
            "MAX_ID was in use at allocation time; the counter wrapped to 1"
        );
    }

    #[test]
    fn lparam_carries_modifiers_low_and_key_high() {
        let x = b("Ctrl+Alt+Shift+F23");
        let l = hotkey_lparam(x);
        assert_eq!(l & 0xFFFF, (MOD_CONTROL | MOD_ALT | MOD_SHIFT) as isize);
        assert_eq!((l >> 16) & 0xFFFF, 0x86);
        let mut r = Registrar::new(FakeSys::default());
        r.apply(&[(T, x)]);
        // a real WM_HOTKEY may carry extra high bits of the low word; only the four modifier bits are compared
        assert_eq!(r.on_hotkey(1, l | MOD_NOREPEAT as isize), Some((T, x)));
    }

    /// REQ-HKY-07 static rule: no keyboard hook, raw input, key-state polling or input synthesis anywhere in this crate (the names are
    /// assembled from parts so that this test does not match itself).
    #[test]
    fn the_crate_reads_no_keys_beyond_its_registered_combinations() {
        let forbidden: Vec<String> = [
            ["SetWindows", "HookEx"],
            ["WH_KEY", "BOARD"],
            ["Send", "Input"],
            ["keybd", "_event"],
            ["GetAsync", "KeyState"],
            ["GetKeyboard", "State"],
            ["RegisterRaw", "InputDevices"],
            ["GetRaw", "InputData"],
        ]
        .iter()
        .map(|p| p.concat())
        .collect();
        let mut dirs = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut scanned = 0;
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let path = e.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|x| x == "rs") {
                    scanned += 1;
                    let text = std::fs::read_to_string(&path).unwrap();
                    for f in &forbidden {
                        assert!(!text.contains(f.as_str()), "{} uses {f}", path.display());
                    }
                }
            }
        }
        assert!(
            scanned >= 10,
            "the scan must inspect the crate sources (scanned {scanned})"
        );
    }
}
