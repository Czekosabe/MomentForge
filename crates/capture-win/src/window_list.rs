//! The list of windows the user can choose from (Task 034, Phase 06-G, ADR 0066): DISCOVERY only - it never creates a capture item, never starts a capture
//! and never takes a picture or a thumbnail of any window (checked statically by `tests/source_rule.rs`).
//!
//! Order of reading, for every handle the system enumerates: (1) the owner process id; (2) the SCOPE filter - in [`ListScope::OwnProcesses`] (the test mode
//! of Task 034) a window is kept only when its process id is in the declared set AND the process still has the declared creation time; nothing else is read
//! about any other window; in [`ListScope::UserSession`] (the product) every window except those of the excluded processes (MomentForge itself); (3) only then
//! visibility, ownership, minimised and cloaked state, tool-window style, display protection, class, title, process image, rectangle and icon.
//!
//! "Available" means only that the window passes the conditions of the list; whether Windows.Graphics.Capture can really capture it is decided when the
//! recording starts (the item creation and the first picture). A protection that cannot be read is not reported as "no protection".
//! Bounded: at most [`MAX_ENTRIES`] entries, titles cut to [`MAX_TITLE`] UTF-16 units, icons of at most [`MAX_ICON_SIDE`] pixels per side. The list lives only
//! in memory of the caller; titles, icons and image paths are never written to logs.
#![forbid(unsafe_code)]

use crate::identity::{USER_TOKEN_PREFIX, image_token};
use recording_core::session::SourceBinding;
use recording_core::source::{Availability, Candidate, SourceIdentity, WindowIdentity};

/// At most this many windows are listed.
pub const MAX_ENTRIES: usize = 256;
/// Titles are cut to this many UTF-16 units by the system layer.
pub const MAX_TITLE: usize = 256;
/// Icons larger than this (per side) are not shown (32 x 32 x 4 bytes = 4 KiB at most, ADR 0066).
pub const MAX_ICON_SIDE: u32 = 32;

/// A small RGBA picture of the window's icon (straight alpha).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Icon {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// What the system layer tells about ONE window that passed the scope filter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowFacts {
    pub visible: bool,
    /// A top-level window without an owner window.
    pub unowned_top_level: bool,
    pub minimised: bool,
    /// Cloaked by the application, the shell or its owner (DWM).
    pub cloaked: bool,
    /// `WS_EX_TOOLWINDOW` (not a window of the task switcher).
    pub tool_window: bool,
    /// `Some(true)`: display affinity other than none; `Some(false)`: none; `None`: it could not be read.
    pub protected: Option<bool>,
    pub class: String,
    pub title: String,
    /// left, top, right, bottom on the screen.
    pub rect: Option<(i32, i32, i32, i32)>,
}

/// The system seen by the list. The real implementation is `window_sys::RealWindows`; tests use a stand-in that records every question asked.
pub trait WindowSys {
    /// Every top-level window handle, in z-order (top first). Nothing else is read.
    fn top_level_windows(&self) -> Vec<u64>;
    /// The process that owns the window (`None` for a stale handle).
    fn owner_pid(&self, hwnd: u64) -> Option<u32>;
    /// The creation time of a process (`None` when it is not running).
    fn process_created(&self, pid: u32) -> Option<u64>;
    /// The facts of one window. Called ONLY for windows that passed the scope filter.
    fn facts(&self, hwnd: u64) -> WindowFacts;
    /// The full image path of a process. Called ONLY for processes of windows that passed the scope filter.
    fn image_path(&self, pid: u32) -> Option<String>;
    /// The icon of one window. Called ONLY for windows that passed the scope filter and are listed.
    fn icon(&self, hwnd: u64) -> Option<Icon>;
}

/// Which windows the list may look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListScope {
    /// Test mode (Task 034 §2): only windows of these own processes (process id, creation time). Nothing of any other window is read beyond its owner id.
    OwnProcesses(Vec<(u32, u64)>),
    /// The product: every window of the session except the windows of the excluded processes.
    UserSession,
}

impl ListScope {
    /// Parses `own:<pid>:<created>[+<pid>:<created>...]` or `session`.
    pub fn parse(s: &str) -> Result<ListScope, String> {
        if s == "session" {
            return Ok(ListScope::UserSession);
        }
        let Some(rest) = s.strip_prefix("own:") else {
            return Err(format!(
                "scope: expected own:<pid>:<created>[+...] or session, got {s:?}"
            ));
        };
        let mut v = Vec::new();
        for part in rest.split('+') {
            let (p, c) = part
                .split_once(':')
                .ok_or("scope: an own process is pid:created")?;
            let pid: u32 = p.parse().map_err(|_| "scope: invalid process id")?;
            let created: u64 = c.parse().map_err(|_| "scope: invalid creation time")?;
            if pid == 0 || created == 0 {
                return Err("scope: process id and creation time must not be zero".into());
            }
            v.push((pid, created));
        }
        if v.is_empty() {
            return Err("scope: no own process".into());
        }
        Ok(ListScope::OwnProcesses(v))
    }

    /// The text form accepted by [`ListScope::parse`].
    pub fn to_arg(&self) -> String {
        match self {
            ListScope::UserSession => "session".into(),
            ListScope::OwnProcesses(v) => format!(
                "own:{}",
                v.iter()
                    .map(|(p, c)| format!("{p}:{c}"))
                    .collect::<Vec<_>>()
                    .join("+")
            ),
        }
    }

    /// True when a window of process `pid` may be looked at. Reads only the creation time of a process that is in the declared set.
    pub fn admits(&self, sys: &dyn WindowSys, pid: u32, exclude: &[u32]) -> bool {
        if exclude.contains(&pid) {
            return false;
        }
        match self {
            ListScope::UserSession => true,
            ListScope::OwnProcesses(v) => v
                .iter()
                .any(|&(p, c)| p == pid && sys.process_created(pid) == Some(c)),
        }
    }
}

/// One listed window. The identity is what is recorded; everything else is display only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowEntry {
    pub identity: WindowIdentity,
    pub title: String,
    /// The file name of the process image (never the full path).
    pub app: String,
    pub icon: Option<Icon>,
    pub availability: Availability,
    pub rect: Option<(i32, i32, i32, i32)>,
    /// Position of this window among the listed windows of the same application (1-based) and their number.
    pub nth_of_app: (usize, usize),
}

impl WindowEntry {
    /// A language-independent text that tells two windows with the same title apart (size, position, handle); the application adds the
    /// ordinal among the windows of the same application ([`WindowEntry::nth_of_app`]) in the interface language (LOC-1).
    pub fn distinguisher(&self) -> String {
        let size = self.rect.map_or("?".to_string(), |(l, t, r, b)| {
            format!("{}×{} @ {},{}", r - l, b - t, l, t)
        });
        format!("{} · ID {:X}", size, self.identity.binding.hwnd)
    }
}

/// Options of one listing.
#[derive(Debug, Clone)]
pub struct ListOptions {
    pub scope: ListScope,
    /// Processes never listed (MomentForge itself and its workers).
    pub exclude_pids: Vec<u32>,
    pub icons: bool,
}

fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

/// Builds one entry for a window that passed the scope filter, or `None` when the window is not a candidate at all (invisible, owned, a tool window, no
/// title, no size).
fn entry(sys: &dyn WindowSys, hwnd: u64, pid: u32, created: u64) -> Option<WindowEntry> {
    let f = sys.facts(hwnd);
    if !f.visible || !f.unowned_top_level || f.tool_window || f.title.trim().is_empty() {
        return None;
    }
    if let Some((l, t, r, b)) = f.rect
        && (r <= l || b <= t)
        && !f.minimised
    {
        return None;
    }
    let path = sys.image_path(pid);
    let image = path.as_deref().map_or_else(String::new, image_token);
    let availability = if path.is_none() {
        Availability::Unsupported(crate::reasons::PROCESS_IDENTITY_UNKNOWN.into())
    } else if f.protected == Some(true) {
        Availability::Unsupported(crate::reasons::CAPTURE_PROTECTED.into())
    } else if f.minimised {
        Availability::Hidden(crate::reasons::MINIMISED.into())
    } else if f.cloaked {
        Availability::Hidden(crate::reasons::CLOAKED.into())
    } else {
        Availability::Available
    };
    let mut title = f.title;
    if title.chars().count() > MAX_TITLE {
        title = title.chars().take(MAX_TITLE).collect();
    }
    Some(WindowEntry {
        identity: WindowIdentity {
            binding: SourceBinding { pid, created, hwnd },
            class: f.class,
            token: image,
        },
        title,
        app: path.as_deref().map_or_else(|| "?".into(), file_name),
        icon: None,
        availability,
        rect: f.rect,
        nth_of_app: (1, 1),
    })
}

/// The list of windows of `opt.scope`, bounded, in z-order. Nothing is captured.
pub fn list_windows_with(sys: &dyn WindowSys, opt: &ListOptions) -> Vec<WindowEntry> {
    let mut out: Vec<WindowEntry> = Vec::new();
    for hwnd in sys.top_level_windows() {
        if out.len() >= MAX_ENTRIES {
            break;
        }
        let Some(pid) = sys.owner_pid(hwnd) else {
            continue;
        };
        // the scope filter comes before ANY other question about the window
        if !opt.scope.admits(sys, pid, &opt.exclude_pids) {
            continue;
        }
        let Some(created) = sys.process_created(pid) else {
            continue;
        };
        if let Some(e) = entry(sys, hwnd, pid, created) {
            out.push(e);
        }
    }
    // tell windows of the same application apart
    let tokens: Vec<String> = out.iter().map(|e| e.identity.token.clone()).collect();
    for (i, e) in out.iter_mut().enumerate() {
        let same: Vec<usize> = tokens
            .iter()
            .enumerate()
            .filter(|(_, t)| **t == tokens[i])
            .map(|(j, _)| j)
            .collect();
        e.nth_of_app = (
            same.iter().position(|&j| j == i).map_or(1, |p| p + 1),
            same.len(),
        );
    }
    if opt.icons {
        for e in &mut out {
            e.icon = sys
                .icon(e.identity.binding.hwnd)
                .filter(|i| i.w <= MAX_ICON_SIDE && i.h <= MAX_ICON_SIDE);
        }
    }
    out
}

/// Describes exactly ONE window (the worker's own discovery of the window the user chose), with the same scope rules; `None` when the window is not in the
/// scope, is not a candidate, or its process is not the declared one.
pub fn describe_with(
    sys: &dyn WindowSys,
    scope: &ListScope,
    exclude: &[u32],
    pid: u32,
    hwnd: u64,
    created: u64,
) -> Option<WindowEntry> {
    if sys.owner_pid(hwnd) != Some(pid) || !scope.admits(sys, pid, exclude) {
        return None;
    }
    if sys.process_created(pid) != Some(created) {
        return None;
    }
    entry(sys, hwnd, pid, created)
}

/// The list of the real windows of `opt.scope` (see [`list_windows_with`]).
pub fn list_windows(opt: &ListOptions) -> Vec<WindowEntry> {
    list_windows_with(&crate::window_sys::RealWindows, opt)
}

/// [`describe_with`] on the real windows.
pub fn describe(
    scope: &ListScope,
    exclude: &[u32],
    pid: u32,
    hwnd: u64,
    created: u64,
) -> Option<WindowEntry> {
    describe_with(
        &crate::window_sys::RealWindows,
        scope,
        exclude,
        pid,
        hwnd,
        created,
    )
}

/// The candidate of the common source model for one entry. The label is display text only (never compared, never logged by the recorder).
pub fn candidate(id: u32, e: &WindowEntry) -> Candidate {
    Candidate {
        id,
        identity: SourceIdentity::Window(e.identity.clone()),
        label: format!("{} — {}", e.title, e.app),
        availability: e.availability.clone(),
    }
}

/// The identity as one text (`pid:hwnd:created:<class as hex>:<image token>`) - what the user confirmed, passed to the worker. Contains no title and no path.
pub fn identity_arg(w: &WindowIdentity) -> String {
    let class_hex: String = w.class.bytes().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}:{}:{}:{}:{}",
        w.binding.pid, w.binding.hwnd, w.binding.created, class_hex, w.token
    )
}

/// Parses [`identity_arg`].
pub fn parse_identity_arg(s: &str) -> Result<WindowIdentity, String> {
    let p: Vec<&str> = s.splitn(6, ':').collect();
    if p.len() != 6 || format!("{}:", p[4]) != USER_TOKEN_PREFIX {
        return Err("confirmed: expected pid:hwnd:created:classhex:user:<image>".into());
    }
    let n = |v: &str, what: &str| -> Result<u64, String> {
        v.parse().map_err(|_| format!("confirmed: invalid {what}"))
    };
    let hex = p[3];
    if !hex.len().is_multiple_of(2) || hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("confirmed: invalid class".into());
    }
    let bytes: Result<Vec<u8>, _> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
        .collect();
    let class = String::from_utf8(bytes.map_err(|_| "confirmed: invalid class")?)
        .map_err(|_| "confirmed: invalid class")?;
    Ok(WindowIdentity {
        binding: SourceBinding {
            pid: u32::try_from(n(p[0], "process id")?)
                .map_err(|_| "confirmed: invalid process id")?,
            hwnd: n(p[1], "window handle")?,
            created: n(p[2], "creation time")?,
        },
        class,
        token: format!("{}{}", USER_TOKEN_PREFIX, p[5]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// A stand-in system that records every question asked about each window.
    #[derive(Default)]
    struct Fake {
        order: Vec<u64>,
        owner: HashMap<u64, u32>,
        created: HashMap<u32, u64>,
        facts: HashMap<u64, WindowFacts>,
        images: HashMap<u32, String>,
        asked_facts: RefCell<Vec<u64>>,
        asked_image: RefCell<Vec<u32>>,
        asked_icon: RefCell<Vec<u64>>,
    }

    impl WindowSys for Fake {
        fn top_level_windows(&self) -> Vec<u64> {
            self.order.clone()
        }
        fn owner_pid(&self, hwnd: u64) -> Option<u32> {
            self.owner.get(&hwnd).copied()
        }
        fn process_created(&self, pid: u32) -> Option<u64> {
            self.created.get(&pid).copied()
        }
        fn facts(&self, hwnd: u64) -> WindowFacts {
            self.asked_facts.borrow_mut().push(hwnd);
            self.facts.get(&hwnd).cloned().unwrap_or_default()
        }
        fn image_path(&self, pid: u32) -> Option<String> {
            self.asked_image.borrow_mut().push(pid);
            self.images.get(&pid).cloned()
        }
        fn icon(&self, hwnd: u64) -> Option<Icon> {
            self.asked_icon.borrow_mut().push(hwnd);
            Some(Icon {
                w: 16,
                h: 16,
                rgba: vec![0; 16 * 16 * 4],
            })
        }
    }

    fn visible(title: &str, class: &str) -> WindowFacts {
        WindowFacts {
            visible: true,
            unowned_top_level: true,
            class: class.into(),
            title: title.into(),
            rect: Some((0, 0, 640, 360)),
            protected: Some(false),
            ..WindowFacts::default()
        }
    }

    /// Process 10 (own, created 100) has two windows with the SAME title; process 20 (own) one; process 30 is a private application of the owner; process 40
    /// reuses the id of a declared own process with another creation time.
    fn machine() -> Fake {
        let mut f = Fake::default();
        for (h, pid, title, class) in [
            (1u64, 10u32, "Same", "A"),
            (2, 30, "Private mail", "P"),
            (3, 10, "Same", "A"),
            (4, 20, "Other", "B"),
            (5, 40, "Reused id", "R"),
        ] {
            f.order.push(h);
            f.owner.insert(h, pid);
            f.facts.insert(h, visible(title, class));
        }
        f.created
            .extend([(10, 100), (20, 200), (30, 300), (40, 999)]);
        f.images.extend([
            (10, r"D:\t\mf-capwin.exe".to_string()),
            (20, r"D:\t\mf-capwin.exe".to_string()),
            (30, r"C:\private\mail.exe".to_string()),
            (40, r"C:\x\r.exe".to_string()),
        ]);
        f
    }

    fn own_scope() -> ListOptions {
        ListOptions {
            scope: ListScope::OwnProcesses(vec![(10, 100), (20, 200), (40, 400)]),
            exclude_pids: vec![],
            icons: true,
        }
    }

    #[test]
    fn the_test_scope_reads_nothing_of_windows_outside_the_own_processes() {
        let f = machine();
        let list = list_windows_with(&f, &own_scope());
        let hwnds: Vec<u64> = list.iter().map(|e| e.identity.binding.hwnd).collect();
        assert_eq!(hwnds, [1, 3, 4]);
        // the private window (process 30) and the window of a reused process id (40, other creation time) were never asked about
        assert_eq!(*f.asked_facts.borrow(), [1, 3, 4]);
        assert!(!f.asked_image.borrow().contains(&30));
        assert!(!f.asked_image.borrow().contains(&40));
        assert_eq!(*f.asked_icon.borrow(), [1, 3, 4]);
    }

    #[test]
    fn windows_with_identical_titles_have_different_identities_and_distinguishers() {
        let f = machine();
        let list = list_windows_with(&f, &own_scope());
        let (a, b) = (&list[0], &list[1]);
        assert_eq!(a.title, b.title);
        assert_ne!(a.identity, b.identity);
        // the windows of process 10 and 20 share the image: three windows of one application
        assert_eq!(
            [a.nth_of_app, b.nth_of_app, list[2].nth_of_app],
            [(1, 3), (2, 3), (3, 3)]
        );
        assert_ne!(a.distinguisher(), b.distinguisher());
        assert!(a.identity.token.starts_with(USER_TOKEN_PREFIX));
    }

    #[test]
    fn hidden_protected_tool_and_untitled_windows_are_classified_not_offered_as_available() {
        let mut f = machine();
        f.facts.get_mut(&1).unwrap().minimised = true;
        f.facts.get_mut(&3).unwrap().protected = Some(true);
        f.facts.get_mut(&4).unwrap().tool_window = true;
        let list = list_windows_with(&f, &own_scope());
        assert_eq!(list.len(), 2, "the tool window is not listed");
        assert!(matches!(list[0].availability, Availability::Hidden(_)));
        assert!(matches!(list[1].availability, Availability::Unsupported(_)));
        let mut g = machine();
        g.facts.get_mut(&4).unwrap().title = "  ".into();
        g.facts.get_mut(&3).unwrap().cloaked = true;
        g.facts.get_mut(&1).unwrap().protected = None; // unreadable protection is not "unprotected" knowledge, but it is not a refusal either
        let list = list_windows_with(&g, &own_scope());
        assert_eq!(list.len(), 2);
        assert!(matches!(list[1].availability, Availability::Hidden(_)));
        assert_eq!(list[0].availability, Availability::Available);
    }

    #[test]
    fn the_session_scope_excludes_momentforge_and_lists_others() {
        let f = machine();
        let opt = ListOptions {
            scope: ListScope::UserSession,
            exclude_pids: vec![10],
            icons: false,
        };
        let list = list_windows_with(&f, &opt);
        let pids: Vec<u32> = list.iter().map(|e| e.identity.binding.pid).collect();
        assert_eq!(pids, [30, 20, 40]);
        assert!(f.asked_icon.borrow().is_empty(), "no icons unless asked");
    }

    #[test]
    fn the_list_is_bounded() {
        let mut f = Fake::default();
        for h in 1..=600u64 {
            f.order.push(h);
            f.owner.insert(h, 10);
            f.facts.insert(h, visible("w", "C"));
        }
        f.created.insert(10, 100);
        f.images.insert(10, "x.exe".into());
        let list = list_windows_with(&f, &own_scope());
        assert_eq!(list.len(), MAX_ENTRIES);
    }

    #[test]
    fn describe_finds_one_window_only_inside_the_scope_and_with_the_declared_process() {
        let f = machine();
        let s = ListScope::OwnProcesses(vec![(10, 100)]);
        assert!(describe_with(&f, &s, &[], 10, 3, 100).is_some());
        assert!(
            describe_with(&f, &s, &[], 30, 2, 300).is_none(),
            "outside the scope"
        );
        assert!(
            describe_with(&f, &s, &[], 10, 4, 100).is_none(),
            "the handle belongs to another process"
        );
        assert!(
            describe_with(&f, &s, &[], 10, 1, 101).is_none(),
            "another creation time"
        );
        assert!(f.asked_facts.borrow().iter().all(|h| [1, 3].contains(h)));
    }

    #[test]
    fn a_reused_handle_of_another_class_or_image_is_another_identity() {
        // deterministic stand-in for handle reuse: the same handle value now names a window of another class / another image
        let f = machine();
        let s = ListScope::OwnProcesses(vec![(10, 100)]);
        let before = describe_with(&f, &s, &[], 10, 1, 100).unwrap().identity;
        let mut g = machine();
        g.facts.get_mut(&1).unwrap().class = "Other".into();
        let after_class = describe_with(&g, &s, &[], 10, 1, 100).unwrap().identity;
        assert_ne!(before, after_class);
        let mut k = machine();
        k.images.insert(10, r"D:\t\other.exe".into());
        let after_image = describe_with(&k, &s, &[], 10, 1, 100).unwrap().identity;
        assert_ne!(before, after_image);
        // the same title on another handle is never the same identity
        assert_ne!(
            before,
            describe_with(&f, &s, &[], 10, 3, 100).unwrap().identity
        );
    }

    #[test]
    fn the_identity_text_round_trips_and_carries_no_title() {
        let f = machine();
        let e = &list_windows_with(&f, &own_scope())[0];
        let s = identity_arg(&e.identity);
        assert!(!s.contains("Same"));
        assert_eq!(parse_identity_arg(&s).unwrap(), e.identity);
        assert!(parse_identity_arg("1:2:3:41:nonce").is_err());
        assert!(parse_identity_arg("1:2:3:aéb0:user:0123456789abcdef").is_err());
        assert!(ListScope::parse("own:1:2+3:4").is_ok());
        assert_eq!(
            ListScope::parse(&own_scope().scope.to_arg()).unwrap(),
            own_scope().scope
        );
        assert!(ListScope::parse("own:0:2").is_err());
        assert!(ListScope::parse("all").is_err());
    }
}
