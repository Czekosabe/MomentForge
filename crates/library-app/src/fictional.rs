//! Fictional sources of everything the application would read from the system or the user (Task 056). Compiled ONLY for the tests of this crate (`cfg(test)`; the evidence images are made by those in-memory tests); a product build contains none of it, so there the system sources are
//! the only ones and nothing below can be reached.
//!
//! In such a build the application cannot read the windows of the desktop (the call of the system enumeration is not compiled in), the monitors, the
//! registered hotkeys of the system (the registrar thread works on a stand-in), Explorer (a reveal is only recorded) or the folder dialog (an answer is
//! scripted). The library, the settings and every path come from the folder the caller gives (`--data-dir`, `--add-folder`).
//!
//! Every fictional title starts with [`TITLE_PREFIX`]. [`FOREIGN_MARKER`] stands for "a name that does not come from here": the provenance check
//! ([`crate::app`]'s `provenance_problem`) refuses a view that shows one, which is how the negative test proves that such a state blocks a screenshot.

#![forbid(unsafe_code)]

use capture_win::monitor_list::{MonitorSys, RawGdiMonitor, RawSource, RawTarget, RawTopology};
use capture_win::window_list::{
    Icon, ListOptions, WindowEntry, WindowFacts, WindowSys, list_windows_with,
};
use std::path::PathBuf;
use std::sync::Mutex;

/// Every fictional window title starts with this.
pub const TITLE_PREFIX: &str = "Fictional ";
/// A synthetic name that the controlled sources never produce (the negative test of the provenance check injects it).
pub const FOREIGN_MARKER: &str = "MF-FOREIGN";

// per thread: the interface of a test runs on the test thread, so parallel tests never see each other's requests
thread_local! {
    static REVEALED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}
static HOTKEY_REGISTRATIONS: Mutex<Vec<(u16, u32, u16)>> = Mutex::new(Vec::new());

/// What the application asked Explorer to show (instead of opening Explorer).
pub fn revealed() -> Vec<PathBuf> {
    REVEALED.with(|r| r.borrow().clone())
}

pub fn record_reveal(p: &std::path::Path) {
    REVEALED.with(|r| r.borrow_mut().push(p.to_path_buf()));
}

/// The registrations the stand-in registrar accepted (id, modifiers, key): proof of what WOULD have been registered; nothing was.
#[allow(
    dead_code,
    reason = "read by the tests that switch the hotkeys on; the evidence build only needs the stand-in registrar"
)]
pub fn hotkey_registrations() -> Vec<(u16, u32, u16)> {
    HOTKEY_REGISTRATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// The windows of an imaginary session.
struct FictionalWindows {
    /// The negative test: windows whose titles are not fictional (they come from the test that built this provider, never from a shared place).
    foreign: Vec<String>,
}

struct Fw {
    title: String,
    app: &'static str,
    protected: bool,
    minimised: bool,
    rect: (i32, i32, i32, i32),
}

fn windows(foreign: &[String]) -> Vec<Fw> {
    let mut v = vec![
        Fw {
            title: format!("{TITLE_PREFIX}Arena - match 1"),
            app: "arena.exe",
            protected: false,
            minimised: false,
            rect: (0, 0, 1920, 1080),
        },
        Fw {
            title: format!("{TITLE_PREFIX}Arena - match 2"),
            app: "arena.exe",
            protected: false,
            minimised: false,
            rect: (40, 40, 1320, 760),
        },
        Fw {
            title: format!("{TITLE_PREFIX}Editor - notes"),
            app: "editor.exe",
            protected: false,
            minimised: false,
            rect: (100, 80, 1500, 900),
        },
        Fw {
            title: format!("{TITLE_PREFIX}Vault (protected)"),
            app: "vault.exe",
            protected: true,
            minimised: false,
            rect: (0, 0, 800, 600),
        },
        Fw {
            title: format!("{TITLE_PREFIX}Tray (minimised)"),
            app: "tray.exe",
            protected: false,
            minimised: true,
            rect: (0, 0, 640, 480),
        },
    ];
    for t in foreign {
        v.push(Fw {
            title: t.clone(),
            app: "foreign.exe",
            protected: false,
            minimised: false,
            rect: (0, 0, 640, 480),
        });
    }
    v
}

const HWND0: u64 = 0x7000;
const PID0: u32 = 7000;

impl WindowSys for FictionalWindows {
    fn top_level_windows(&self) -> Vec<u64> {
        (0..windows(&self.foreign).len() as u64)
            .map(|i| HWND0 + i)
            .collect()
    }
    fn owner_pid(&self, hwnd: u64) -> Option<u32> {
        let i = hwnd.checked_sub(HWND0)? as usize;
        (i < windows(&self.foreign).len()).then_some(PID0 + i as u32)
    }
    fn process_created(&self, pid: u32) -> Option<u64> {
        pid.checked_sub(PID0).map(|i| 1000 + u64::from(i))
    }
    fn facts(&self, hwnd: u64) -> WindowFacts {
        let w = windows(&self.foreign);
        let Some(f) = hwnd.checked_sub(HWND0).and_then(|i| w.get(i as usize)) else {
            return WindowFacts::default();
        };
        WindowFacts {
            visible: true,
            unowned_top_level: true,
            minimised: f.minimised,
            cloaked: false,
            tool_window: false,
            protected: Some(f.protected),
            class: "FictionalClass".into(),
            title: f.title.clone(),
            rect: Some(f.rect),
        }
    }
    fn image_path(&self, pid: u32) -> Option<String> {
        let w = windows(&self.foreign);
        let f = w.get(pid.checked_sub(PID0)? as usize)?;
        Some(format!(r"C:\Fictional\{}", f.app))
    }
    fn icon(&self, _hwnd: u64) -> Option<Icon> {
        None
    }
}

/// How the recorder asks for the windows (the product: the system; here: the imaginary session).
pub type WindowProvider = std::sync::Arc<dyn Fn(&ListOptions) -> Vec<WindowEntry> + Send + Sync>;

/// The listing of the windows of the imaginary session (the same filtering and identity code as the real listing, over the fictional facts); `foreign`
/// are extra windows whose titles are NOT fictional (only the negative test passes any).
pub fn provider(foreign: Vec<String>) -> WindowProvider {
    std::sync::Arc::new(move |opt: &ListOptions| {
        let sys = FictionalWindows {
            foreign: foreign.clone(),
        };
        list_windows_with(
            &sys,
            &ListOptions {
                scope: opt.scope.clone(),
                exclude_pids: opt.exclude_pids.clone(),
                icons: false,
            },
        )
    })
}

/// The fresh description of one fictional window (what the recorder asks right before a start).
pub fn describe(
    scope: &capture_win::window_list::ListScope,
    exclude: &[u32],
    pid: u32,
    hwnd: u64,
    created: u64,
) -> Option<WindowEntry> {
    capture_win::window_list::describe_with(
        &FictionalWindows {
            foreign: Vec::new(),
        },
        scope,
        exclude,
        pid,
        hwnd,
        created,
    )
}

/// The ordinary fictional listing.
pub fn list_windows(opt: &ListOptions) -> Vec<WindowEntry> {
    (provider(Vec::new()))(opt)
}
/// Two fictional monitors (one primary), the names and device paths are invented.
pub struct FictionalMonitors;

impl MonitorSys for FictionalMonitors {
    fn read(&self) -> RawTopology {
        let target = |id: u32, name: &str, path: &str, connector: u32| RawTarget {
            adapter_luid: 0xF1C7,
            id,
            available: true,
            technology: 5,
            rotation: 1,
            refresh: (60000, 1000),
            friendly: name.into(),
            device_path: path.into(),
            edid: Some((0x0F1C, 0x7000 + id as u16)),
            connector,
        };
        let source = |id: u32, n: u32, x: i32, t: RawTarget| RawSource {
            adapter_luid: 0xF1C7,
            id,
            gdi_name: format!(r"\\.\DISPLAY{n}"),
            width: 1920,
            height: 1080,
            x,
            y: 0,
            targets: vec![t],
        };
        let gdi = |h: u64, n: u32, primary: bool| RawGdiMonitor {
            hmonitor: h,
            gdi_name: format!(r"\\.\DISPLAY{n}"),
            primary,
            dpi: Some(96),
        };
        RawTopology {
            sources: vec![
                source(
                    0,
                    1,
                    0,
                    target(10, "Fictional Display A", "fictional-path-a", 1),
                ),
                source(
                    1,
                    2,
                    1920,
                    target(11, "Fictional Display B", "fictional-path-b", 2),
                ),
            ],
            monitors: vec![gdi(0xF001, 1, true), gdi(0xF002, 2, false)],
            problem: None,
        }
    }
}

/// The registrar of the stand-in: accepts every registration and remembers it; the system is never asked.
pub struct FictionalHotkeys;

impl crate::hotkeys::HotkeySys for FictionalHotkeys {
    fn register(&mut self, id: u16, mods: u32, vk: u16) -> Result<(), u32> {
        HOTKEY_REGISTRATIONS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((id, mods, vk));
        Ok(())
    }
    fn unregister(&mut self, _id: u16) -> Result<(), u32> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use capture_win::window_list::ListScope;

    fn opt() -> ListOptions {
        ListOptions {
            scope: ListScope::UserSession,
            exclude_pids: Vec::new(),
            icons: false,
        }
    }

    #[test]
    fn every_listed_window_is_fictional_and_the_protected_and_minimised_ones_say_so() {
        let l = list_windows(&opt());
        assert_eq!(l.len(), 5, "{l:?}");
        assert!(l.iter().all(|e| e.title.starts_with(TITLE_PREFIX)));
        assert!(
            l.iter()
                .filter(|e| e.title.contains("Arena"))
                .all(|e| e.app == "arena.exe" && e.nth_of_app.1 == 2),
            "two windows of one application tell themselves apart"
        );
        assert!(
            l.iter()
                .any(|e| e.availability != recording_core::source::Availability::Available),
            "an unavailable window with a reason exists in the list"
        );
    }

    #[test]
    fn a_foreign_window_is_listed_only_by_a_provider_that_was_given_one() {
        assert!(
            !list_windows(&opt())
                .iter()
                .any(|e| e.title.contains(FOREIGN_MARKER))
        );
        let p = provider(vec![format!("{FOREIGN_MARKER} synthetic")]);
        assert!(p(&opt()).iter().any(|e| e.title.contains(FOREIGN_MARKER)));
        assert!(
            !list_windows(&opt())
                .iter()
                .any(|e| e.title.contains(FOREIGN_MARKER)),
            "another provider is not affected"
        );
    }
}
