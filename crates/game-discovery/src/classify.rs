//! Snapshot + rules + installed games → candidates, each with its evidence, effective policy and explicit notes.
//!
//! Principles (Task 025):
//! * **Evidence, not names.** An unknown program is never a game because of its name. A game needs positive evidence: a user rule, an installed-game
//!   record, a store library layout, or Minecraft-specific evidence. A fullscreen/borderless window with none of these is only [`Kind::Possible`]
//!   (offered for a manual choice, never selected automatically) — this is what keeps video players, browsers in F11 and slide shows out.
//! * **Launcher ≠ game ≠ helper.** Launchers and store clients are reported as [`Kind::Launcher`]; crash handlers, anti-cheat services and web helpers
//!   are helpers; child processes without a window are attached to the game that owns them.
//! * **No window, no video source** (REQ-SRC-02): a process without a capturable window can be known (user rule, installed game) but is not eligible.
//! * **Partial identity is never trusted** for automatic decisions (creation time unknown).
//! * **Block wins.** The policy comes from [`RuleSet::resolve`].
//!
//! Reading only: no memory of the process is read, no module list, no command line, no handle is held after the snapshot.

use crate::builtin::{self, Minecraft, ToolKind};
use crate::installed::InstalledIndex;
use crate::model::{ProcessIdentity, ProcessInfo, Snapshot, WindowInfo};
use crate::paths;
use crate::rules::{Policy, RuleSet};
use std::collections::{BTreeMap, HashMap};

pub const MAX_HELPERS_LISTED: usize = 64;
const MAX_ANCESTOR_DEPTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Game,
    /// Looks like a full-screen application but nothing says "game": manual choice only.
    Possible,
    Launcher,
    Helper,
    Browser,
    Media,
    Overlay,
    System,
    Other,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Game => "game",
            Kind::Possible => "possible",
            Kind::Launcher => "launcher",
            Kind::Helper => "helper",
            Kind::Browser => "browser",
            Kind::Media => "media",
            Kind::Overlay => "overlay",
            Kind::System => "system",
            Kind::Other => "other",
        }
    }
    fn from_tool(t: ToolKind) -> Kind {
        match t {
            ToolKind::Launcher => Kind::Launcher,
            ToolKind::Helper => Kind::Helper,
            ToolKind::Browser => Kind::Browser,
            ToolKind::Media => Kind::Media,
            ToolKind::Overlay => Kind::Overlay,
            ToolKind::System => Kind::System,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evidence {
    UserRule { label: String },
    Installed { store: &'static str, name: String },
    Library(&'static str),
    MinecraftJava,
    MinecraftBedrock,
    FullscreenWindow,
    Tool(&'static str),
}

impl std::fmt::Display for Evidence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Evidence::UserRule { label } => write!(f, "user rule '{label}'"),
            Evidence::Installed { store, name } => write!(f, "installed game '{name}' ({store})"),
            Evidence::Library(l) => write!(f, "located in a {l}"),
            Evidence::MinecraftJava => write!(
                f,
                "Minecraft Java: Java runtime + LWJGL/GLFW window titled 'Minecraft…'"
            ),
            Evidence::MinecraftBedrock => write!(f, "Minecraft Bedrock: store install layout"),
            Evidence::FullscreenWindow => {
                write!(f, "window covers its monitor (no other evidence)")
            }
            Evidence::Tool(t) => write!(f, "{t}"),
        }
    }
}

/// Explicit statements about what was not possible or why a candidate is not selectable (REQ-GDI: unsupported cases are reported, not hidden).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    /// Creation time unknown (process not openable): PID reuse cannot be excluded.
    IdentityPartial,
    /// The image path is unknown, so path-based evidence could not be evaluated.
    ImagePathUnknown,
    NoCapturableWindow,
    Minimized,
    Blocked {
        label: String,
    },
    Ignored {
        label: String,
    },
    ManualOnly,
    OverlappingRules(usize),
    /// A Java program with a game-style window that is not titled "Minecraft…": not decided.
    JavaGameWindowUnconfirmed,
}

impl std::fmt::Display for Note {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Note::IdentityPartial => write!(
                f,
                "identity incomplete (process creation time unreadable): not eligible for automatic choice"
            ),
            Note::ImagePathUnknown => write!(f, "image path unreadable: path evidence unavailable"),
            Note::NoCapturableWindow => write!(f, "no capturable window: not a video source"),
            Note::Minimized => write!(f, "window minimized"),
            Note::Blocked { label } => write!(f, "blocked by rule '{label}' (absolute)"),
            Note::Ignored { label } => write!(
                f,
                "ignored by rule '{label}' (manual choice still possible)"
            ),
            Note::ManualOnly => write!(f, "manual choice only"),
            Note::OverlappingRules(n) => write!(
                f,
                "{n} other rule(s) also match; the most specific / strictest decided"
            ),
            Note::JavaGameWindowUnconfirmed => write!(
                f,
                "Java program with a game-style window but no 'Minecraft' title: not classified as Minecraft"
            ),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct WindowSummary {
    pub hwnd: u64,
    pub class: String,
    /// In memory only; present for Game/Possible candidates, never persisted.
    pub title: String,
    pub width: i64,
    pub height: i64,
    pub fullscreen_like: bool,
    pub minimized: bool,
    pub foreground: bool,
}

/// `Debug` never prints the window title (private text).
impl std::fmt::Debug for WindowSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowSummary")
            .field("hwnd", &self.hwnd)
            .field("class", &self.class)
            .field(
                "title",
                &format_args!("<{} chars, redacted>", self.title.chars().count()),
            )
            .field("width", &self.width)
            .field("height", &self.height)
            .field("fullscreen_like", &self.fullscreen_like)
            .field("minimized", &self.minimized)
            .field("foreground", &self.foreground)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub identity: ProcessIdentity,
    pub exe_name: String,
    pub image_path: Option<String>,
    pub kind: Kind,
    pub evidence: Vec<Evidence>,
    pub policy: Policy,
    /// Deciding rule index (into the `RuleSet` used for the classification).
    pub rule: Option<usize>,
    pub window: Option<WindowSummary>,
    /// Root of the group of processes that form one application (the process itself when it has no candidate ancestor of the same install).
    pub group: ProcessIdentity,
    /// Window-less descendant processes (helpers), capped at [`MAX_HELPERS_LISTED`].
    pub helpers: Vec<u32>,
    pub helper_total: usize,
    pub notes: Vec<Note>,
    /// May the application be chosen automatically as a source? (game, complete identity, capturable window, policy allows, not blocked)
    pub auto_eligible: bool,
    /// May the user choose it by hand? (everything but Block and non-games without a window)
    pub manual_eligible: bool,
    /// A running game with complete identity whose policy allows automatic choice, whether or not a capturable window exists right now (hidden on another
    /// virtual desktop, between mode switches): lets the tracker HOLD an existing choice instead of dropping it. Never a reason to START a choice.
    pub holdable: bool,
}

impl Candidate {
    pub fn display_name(&self) -> String {
        for e in &self.evidence {
            match e {
                Evidence::Installed { name, .. } => return name.clone(),
                Evidence::UserRule { label } if !label.is_empty() => return label.clone(),
                _ => {}
            }
        }
        self.exe_name.clone()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub processes: usize,
    pub windows: usize,
    pub capturable_windows: usize,
    pub by_kind: BTreeMap<&'static str, usize>,
    pub processes_without_path: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Classification {
    pub candidates: Vec<Candidate>,
    pub stats: Stats,
}

impl Classification {
    pub fn get(&self, id: ProcessIdentity) -> Option<&Candidate> {
        self.candidates.iter().find(|c| c.identity == id)
    }
}

#[derive(Debug)]
pub struct Classifier<'a> {
    pub rules: &'a RuleSet,
    pub installed: &'a InstalledIndex,
}

impl<'a> Classifier<'a> {
    pub fn new(rules: &'a RuleSet, installed: &'a InstalledIndex) -> Self {
        Self { rules, installed }
    }

    pub fn classify(&self, snap: &Snapshot) -> Classification {
        let by_pid: HashMap<u32, &ProcessInfo> =
            snap.processes.iter().map(|p| (p.identity.pid, p)).collect();
        let mut windows_of: HashMap<u32, Vec<&WindowInfo>> = HashMap::new();
        for w in &snap.windows {
            windows_of.entry(w.pid).or_default().push(w);
        }
        let mut stats = Stats {
            processes: snap.processes.len(),
            windows: snap.windows.len(),
            capturable_windows: snap.windows.iter().filter(|w| w.capturable()).count(),
            ..Stats::default()
        };
        stats.processes_without_path = snap
            .processes
            .iter()
            .filter(|p| p.image_path.is_none())
            .count();

        let mut cands: Vec<Candidate> = Vec::new();
        for p in &snap.processes {
            let wins: &[&WindowInfo] = windows_of
                .get(&p.identity.pid)
                .map(|v| v.as_slice())
                .unwrap_or(&[]);
            let parent_exe = verified_parent(&by_pid, p).map(|pp| pp.exe_name.as_str());
            let c = self.classify_process(p, wins, parent_exe, snap.foreground);
            *stats.by_kind.entry(c.kind.as_str()).or_insert(0) += 1;
            if matches!(c.kind, Kind::Game | Kind::Possible | Kind::Launcher) {
                cands.push(c);
            }
        }
        // stable, deterministic order: games first, then by name and identity
        cands.sort_by(|a, b| {
            (a.kind as u8)
                .cmp(&(b.kind as u8))
                .then_with(|| a.exe_name.cmp(&b.exe_name))
                .then_with(|| a.identity.cmp(&b.identity))
        });
        attach_groups_and_helpers(&mut cands, snap, &by_pid);
        Classification {
            candidates: cands,
            stats,
        }
    }

    /// Classify one process (public so `explain` can show the reasoning for any PID).
    pub fn classify_process(
        &self,
        p: &ProcessInfo,
        wins: &[&WindowInfo],
        parent_exe: Option<&str>,
        foreground: Option<u64>,
    ) -> Candidate {
        let res = self.rules.resolve(p, wins, parent_exe);
        let cap: Vec<&WindowInfo> = wins.iter().copied().filter(|w| w.capturable()).collect();
        let mut evidence: Vec<Evidence> = Vec::new();
        let mut notes: Vec<Note> = Vec::new();
        let mut kind = Kind::Other;
        let mut default_policy = Policy::Auto;

        let tool = builtin::tool_kind(&p.exe_name, p.image_path.as_deref());
        // a rule on a directory or a bare name must not turn a crash handler, launcher or browser inside that directory into a game; only an exact
        // executable path (a deliberate choice of that very file) overrides the built-in tables
        let exact_rule = res
            .as_ref()
            .is_some_and(|r| self.rules.rules()[r.rule].matcher.exe_path.is_some());
        let user_declared =
            res.as_ref().is_some_and(|r| r.policy.declares_app()) && (tool.is_none() || exact_rule);
        let win_pairs: Vec<(&str, &str)> = wins
            .iter()
            .map(|w| (w.class.as_str(), w.title.as_str()))
            .collect();
        let mc = builtin::minecraft(&p.exe_name, p.image_path.as_deref(), &win_pairs);
        let installed = p
            .image_path
            .as_deref()
            .and_then(|ip| self.installed.find(ip));
        let layout = p.image_path.as_deref().and_then(builtin::library_layout);

        if user_declared {
            kind = Kind::Game;
            let label = res
                .as_ref()
                .map(|r| self.rules.rules()[r.rule].label.clone())
                .unwrap_or_default();
            evidence.push(Evidence::UserRule { label });
        } else if let Some((t, why)) = tool {
            kind = Kind::from_tool(t);
            evidence.push(Evidence::Tool(why));
        } else if let Some(m) = mc {
            match m {
                Minecraft::Java => {
                    kind = Kind::Game;
                    evidence.push(Evidence::MinecraftJava);
                }
                Minecraft::Bedrock => {
                    kind = Kind::Game;
                    evidence.push(Evidence::MinecraftBedrock);
                }
                Minecraft::JavaGameWindowOnly => {
                    kind = Kind::Possible;
                    default_policy = Policy::ManualOnly;
                    notes.push(Note::JavaGameWindowUnconfirmed);
                }
            }
        } else if let Some(g) = installed {
            kind = Kind::Game;
            evidence.push(Evidence::Installed {
                store: g.store,
                name: g.name.clone(),
            });
        } else if let (Some(l), true) = (layout, wins.iter().any(|w| w.real_window())) {
            kind = Kind::Game;
            evidence.push(Evidence::Library(l));
        } else if cap.iter().any(|w| w.fullscreen_like()) {
            kind = Kind::Possible;
            default_policy = Policy::ManualOnly;
            evidence.push(Evidence::FullscreenWindow);
        }

        // effective policy
        let mut policy = default_policy;
        let mut rule_idx = None;
        if let Some(r) = &res {
            rule_idx = Some(r.rule);
            policy = r.policy;
            let label = self.rules.rules()[r.rule].label.clone();
            match r.policy {
                Policy::Block => notes.push(Note::Blocked { label }),
                Policy::Ignore => notes.push(Note::Ignored { label }),
                Policy::ManualOnly => notes.push(Note::ManualOnly),
                _ => {}
            }
            if r.also_matched > 0 {
                notes.push(Note::OverlappingRules(r.also_matched));
            }
        } else if default_policy == Policy::ManualOnly {
            notes.push(Note::ManualOnly);
        }
        // Block/Ignore rules without any other evidence still produce a record only when the process has a window (the UI can explain them)
        if kind == Kind::Other
            && matches!(policy, Policy::Block | Policy::Ignore)
            && res.is_some()
            && !cap.is_empty()
        {
            kind = Kind::Possible;
        }

        if !p.identity.is_complete() {
            notes.push(Note::IdentityPartial);
        }
        if p.image_path.is_none() {
            notes.push(Note::ImagePathUnknown);
        }
        let main = cap
            .iter()
            .copied()
            .find(|w| Some(w.hwnd) == foreground)
            .or_else(|| cap.iter().copied().max_by_key(|w| w.rect.area()));
        if main.is_none() && matches!(kind, Kind::Game | Kind::Possible) {
            notes.push(Note::NoCapturableWindow);
        }
        if main.is_some_and(|w| w.minimized) {
            notes.push(Note::Minimized);
        }
        let window = main
            .filter(|_| matches!(kind, Kind::Game | Kind::Possible))
            .map(|w| WindowSummary {
                hwnd: w.hwnd,
                class: w.class.clone(),
                title: w.title.clone(),
                width: w.rect.width(),
                height: w.rect.height(),
                fullscreen_like: w.fullscreen_like(),
                minimized: w.minimized,
                foreground: Some(w.hwnd) == foreground,
            });
        let is_app = matches!(kind, Kind::Game | Kind::Possible);
        let has_window = window.is_some();
        let auto_eligible =
            kind == Kind::Game && has_window && p.identity.is_complete() && policy.allows_auto();
        let manual_eligible = is_app && has_window && policy != Policy::Block;
        let holdable = kind == Kind::Game && p.identity.is_complete() && policy.allows_auto();
        Candidate {
            identity: p.identity,
            exe_name: p.exe_name.clone(),
            image_path: p.image_path.clone(),
            kind,
            evidence,
            policy,
            rule: rule_idx,
            window,
            group: p.identity,
            helpers: Vec::new(),
            helper_total: 0,
            notes,
            auto_eligible,
            manual_eligible,
            holdable,
        }
    }
}

/// The parent process, only when it is plausibly the real parent: it must not have been created after the child (PID reuse guard).
fn verified_parent<'a>(
    by_pid: &HashMap<u32, &'a ProcessInfo>,
    child: &ProcessInfo,
) -> Option<&'a ProcessInfo> {
    let pp = by_pid.get(&child.parent_pid).copied()?;
    if pp.identity.pid == child.identity.pid {
        return None;
    }
    let (pc, cc) = (pp.identity.created, child.identity.created);
    if pc != 0 && cc != 0 && pc > cc {
        return None;
    }
    Some(pp)
}

fn attach_groups_and_helpers(
    cands: &mut [Candidate],
    snap: &Snapshot,
    by_pid: &HashMap<u32, &ProcessInfo>,
) {
    let idx_of: HashMap<ProcessIdentity, usize> = cands
        .iter()
        .enumerate()
        .map(|(i, c)| (c.identity, i))
        .collect();
    // group: climb to the topmost ancestor that is a Game/Possible candidate of the same install dir (or same exe name)
    for i in 0..cands.len() {
        if !matches!(cands[i].kind, Kind::Game | Kind::Possible) {
            continue;
        }
        let mut root = cands[i].identity;
        let mut cur = match by_pid.get(&cands[i].identity.pid) {
            Some(p) => *p,
            None => continue,
        };
        for _ in 0..MAX_ANCESTOR_DEPTH {
            let Some(par) = verified_parent(by_pid, cur) else {
                break;
            };
            if let Some(&j) = idx_of.get(&par.identity)
                && matches!(cands[j].kind, Kind::Game | Kind::Possible)
                && same_install(&cands[i], &cands[j])
            {
                root = par.identity;
            }
            cur = par;
        }
        cands[i].group = root;
    }
    // Block propagates through a group: when the root of a group is blocked, every process of that group is blocked too (a blocked game must not
    // come back through a child process or a second window of the same install)
    for i in 0..cands.len() {
        let g = cands[i].group;
        if g == cands[i].identity || cands[i].policy == Policy::Block {
            continue;
        }
        if let Some(&j) = idx_of.get(&g)
            && cands[j].policy == Policy::Block
        {
            let label = cands[j]
                .notes
                .iter()
                .find_map(|n| match n {
                    Note::Blocked { label } => Some(label.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            let c = &mut cands[i];
            c.policy = Policy::Block;
            c.auto_eligible = false;
            c.manual_eligible = false;
            c.holdable = false;
            c.notes.push(Note::Blocked { label });
        }
    }
    // helpers: window-less, non-candidate descendants of each Game/Possible candidate
    let mut children: HashMap<u32, Vec<&ProcessInfo>> = HashMap::new();
    for p in &snap.processes {
        children.entry(p.parent_pid).or_default().push(p);
    }
    let with_window: std::collections::HashSet<u32> = snap
        .windows
        .iter()
        .filter(|w| w.capturable())
        .map(|w| w.pid)
        .collect();
    for c in cands
        .iter_mut()
        .filter(|c| matches!(c.kind, Kind::Game | Kind::Possible))
    {
        let mut stack = vec![(c.identity, 0usize)];
        let mut seen = std::collections::HashSet::new();
        while let Some((id, depth)) = stack.pop() {
            if depth >= MAX_ANCESTOR_DEPTH || !seen.insert(id.pid) {
                continue;
            }
            for ch in children.get(&id.pid).into_iter().flatten() {
                let (pc, cc) = (id.created, ch.identity.created);
                if pc != 0 && cc != 0 && pc > cc {
                    continue; // a PID-reuse artefact: not really its child
                }
                if idx_of.contains_key(&ch.identity) || with_window.contains(&ch.identity.pid) {
                    continue; // another candidate or something with its own window is not a "helper"
                }
                c.helper_total += 1;
                if c.helpers.len() < MAX_HELPERS_LISTED {
                    c.helpers.push(ch.identity.pid);
                }
                stack.push((ch.identity, depth + 1));
            }
        }
    }
}

fn same_install(a: &Candidate, b: &Candidate) -> bool {
    match (&a.image_path, &b.image_path) {
        (Some(pa), Some(pb)) => paths::parent(pa) == paths::parent(pb) || a.exe_name == b.exe_name,
        _ => a.exe_name == b.exe_name,
    }
}
