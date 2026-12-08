//! Plain data exchanged between the Windows snapshot source, the classifier and the tracker.

use crate::paths;

/// A process is identified by its PID **and** its creation time (FILETIME, 100 ns units). A PID alone is reused by Windows; the pair is not
/// (REQ-SRC-03). `created == 0` means "creation time unknown" (the process could not be opened): such an identity is *partial* and is never
/// trusted for automatic decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub created: u64,
}

impl ProcessIdentity {
    pub fn new(pid: u32, created: u64) -> Self {
        Self { pid, created }
    }
    pub fn is_complete(&self) -> bool {
        self.created != 0
    }
}

impl std::fmt::Display for ProcessIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}@{:x}", self.pid, self.created)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub identity: ProcessIdentity,
    pub parent_pid: u32,
    /// Lower-cased file name (`javaw.exe`) as reported by the process list; always present.
    pub exe_name: String,
    /// Normalised full image path ([`paths::normalize`]); `None` when the process could not be opened (protected/other session).
    pub image_path: Option<String>,
}

impl ProcessInfo {
    pub fn new(
        pid: u32,
        created: u64,
        parent_pid: u32,
        exe_name: &str,
        image_path: Option<&str>,
    ) -> Self {
        Self {
            identity: ProcessIdentity::new(pid, created),
            parent_pid,
            exe_name: exe_name.to_lowercase(),
            image_path: image_path.map(paths::normalize),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }
    pub fn width(&self) -> i64 {
        (self.right as i64 - self.left as i64).max(0)
    }
    pub fn height(&self) -> i64 {
        (self.bottom as i64 - self.top as i64).max(0)
    }
    pub fn area(&self) -> i64 {
        self.width() * self.height()
    }
    /// Area of the intersection with `other` (0 when disjoint).
    pub fn overlap(&self, other: &Rect) -> i64 {
        let w = (self.right.min(other.right) as i64 - self.left.max(other.left) as i64).max(0);
        let h = (self.bottom.min(other.bottom) as i64 - self.top.max(other.top) as i64).max(0);
        w * h
    }
}

/// One top-level window. `title` lives in memory only: it can contain private text and is never persisted or logged by this crate.
#[derive(Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub hwnd: u64,
    pub pid: u32,
    pub title: String,
    pub class: String,
    pub rect: Rect,
    /// Rectangle of the monitor that contains most of the window (empty when unknown).
    pub monitor: Rect,
    pub visible: bool,
    pub minimized: bool,
    /// DWM "cloaked" (hidden UWP frames, windows on another virtual desktop): never a capture source.
    pub cloaked: bool,
    pub tool_window: bool,
    pub has_owner: bool,
    /// `WS_CAPTION` present (a borderless/fullscreen window has none).
    pub caption: bool,
}

impl WindowInfo {
    /// A plain visible window of the given size, for tests and fixtures.
    pub fn simple(
        hwnd: u64,
        pid: u32,
        class: &str,
        title: &str,
        rect: Rect,
        monitor: Rect,
    ) -> Self {
        Self {
            hwnd,
            pid,
            title: title.to_string(),
            class: class.to_string(),
            rect,
            monitor,
            visible: true,
            minimized: false,
            cloaked: false,
            tool_window: false,
            has_owner: false,
            caption: true,
        }
    }

    /// Can this window be a capture source at all? (REQ-SRC-02: no window, no automatic video source.)
    pub fn capturable(&self) -> bool {
        self.real_window() && !self.cloaked
    }

    /// A normal application window that exists (visible, not a tool/owned popup, not tiny), whether or not it can be captured right now: a cloaked
    /// window (another virtual desktop) still proves that the program has a window.
    pub fn real_window(&self) -> bool {
        self.visible
            && !self.tool_window
            && !self.has_owner
            // a minimized window reports a tiny off-screen rectangle (about 160x28 at -32000,-32000): its size says nothing, the game is still running
            && (self.minimized || (self.rect.width() >= MIN_WINDOW_W && self.rect.height() >= MIN_WINDOW_H))
    }

    /// The window covers (almost) its whole monitor: exclusive/borderless fullscreen look. Needs a known monitor.
    pub fn fullscreen_like(&self) -> bool {
        let m = self.monitor.area();
        if m == 0 || self.minimized {
            return false;
        }
        // ≥ 98 % of the monitor area is covered and the window starts at (nearly) the monitor origin
        self.rect.overlap(&self.monitor) * 100 >= m * 98
            && (self.rect.left - self.monitor.left).abs() <= 2
            && (self.rect.top - self.monitor.top).abs() <= 2
    }
}

pub const MIN_WINDOW_W: i64 = 320;
pub const MIN_WINDOW_H: i64 = 180;

/// What the system looked like at one instant.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub processes: Vec<ProcessInfo>,
    pub windows: Vec<WindowInfo>,
    pub foreground: Option<u64>,
    /// Monotonic milliseconds of the capture (arbitrary origin; only differences matter).
    pub taken_ms: u64,
    /// `false` when the process list could not be read completely: the tracker then never ends a session on this snapshot.
    pub complete: bool,
    /// Counts of items dropped by the hard limits (reported, never silent).
    pub truncated_processes: u32,
    pub truncated_windows: u32,
}

impl Snapshot {
    pub fn process(&self, pid: u32) -> Option<&ProcessInfo> {
        self.processes.iter().find(|p| p.identity.pid == pid)
    }
}

/// `Debug` never prints the title (it can contain private text such as document or chat names; review of Task 025).
impl std::fmt::Debug for WindowInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowInfo")
            .field("hwnd", &self.hwnd)
            .field("pid", &self.pid)
            .field(
                "title",
                &format_args!("<{} chars, redacted>", self.title.chars().count()),
            )
            .field("class", &self.class)
            .field("rect", &self.rect)
            .field("monitor", &self.monitor)
            .field("visible", &self.visible)
            .field("minimized", &self.minimized)
            .field("cloaked", &self.cloaked)
            .field("tool_window", &self.tool_window)
            .field("has_owner", &self.has_owner)
            .field("caption", &self.caption)
            .finish()
    }
}
