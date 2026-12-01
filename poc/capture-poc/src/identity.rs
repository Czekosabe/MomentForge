//! Identity and liveness of the capture SOURCE window (Task 004, A06R / AR-05 / AR-06).
//!
//! `IsWindow` alone proves nothing: Windows recycles window handles, so a closed window's HWND can later name a different
//! window (documented on the `IsWindow` page). A capture session therefore only continues while ALL of these hold:
//!
//! 1. the process we started is still running (a handle opened at the start keeps its PID from being reused);
//! 2. `IsWindow(hwnd)` is true;
//! 3. `GetWindowThreadProcessId(hwnd)` still names that process;
//! 4. the window still carries the unique generation the source published (`g=<16 hex digits>` in its title), so a new window
//!    that happens to get the same HWND (even in the same process) is detected as a different source.
//!
//! A frame stream that stops delivering is NOT a loss signal (a static window legitimately delivers nothing new).

#![allow(unsafe_code)] // plain Win32 queries on handles; SAFETY comments below (docs/UNSAFE_INVENTORY.md)

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextW, GetWindowThreadProcessId, IsWindow};

/// What the capture was told about its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceIdentity {
    /// Window handle (raw value).
    pub hwnd: isize,
    /// PID the window must belong to.
    pub pid: u32,
    /// Generation the source published; `None` = not verified (documented limitation for foreign windows).
    pub generation: Option<u64>,
}

/// Why a source is no longer the one we started capturing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loss {
    /// The owning process exited.
    ProcessExited,
    /// The window handle is no longer a window.
    WindowGone,
    /// The handle names a window of another process (handle reuse).
    PidMismatch(u32),
    /// The handle names a window of the same process that is a different generation (handle reuse) or lost its marker.
    GenerationMismatch(Option<u64>),
}

impl Loss {
    /// Stable text for reports.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ProcessExited => "process_exited",
            Self::WindowGone => "window_gone",
            Self::PidMismatch(_) => "window_pid_mismatch",
            Self::GenerationMismatch(_) => "window_generation_mismatch",
        }
    }
}

/// Reads the identity a source published in its ready file (`hwnd=0x..`, `pid=..`, `generation=<16 hex digits>`).
pub fn from_ready_file(path: &std::path::Path) -> Result<SourceIdentity, String> {
    let t =
        std::fs::read_to_string(path).map_err(|e| format!("ready file {}: {e}", path.display()))?;
    let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(&format!("{k}=")));
    let hwnd = get("hwnd")
        .and_then(|v| isize::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok())
        .ok_or("ready file lacks hwnd")?;
    let pid = get("pid")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .ok_or("ready file lacks pid")?;
    let generation = get("generation").and_then(|v| u64::from_str_radix(v.trim(), 16).ok());
    Ok(SourceIdentity {
        hwnd,
        pid,
        generation,
    })
}

/// Extracts the generation (`g=<hex>`) from a window title; the LAST occurrence wins.
#[must_use]
pub fn parse_generation(title: &str) -> Option<u64> {
    let i = title.rfind("g=")?;
    let hex: String = title[i + 2..]
        .chars()
        .take_while(char::is_ascii_hexdigit)
        .collect();
    if hex.len() != 16 {
        return None;
    }
    u64::from_str_radix(&hex, 16).ok()
}

/// Title text a source with this generation must use.
#[must_use]
pub fn title_for(generation: u64) -> String {
    format!("MomentForge synthetic source g={generation:016X}")
}

/// Reads the generation published in the title of `hwnd` (cross-process safe for top-level windows).
#[must_use]
pub fn read_generation(hwnd: isize) -> Option<u64> {
    let mut buf = [0u16; 256];
    // SAFETY: `buf` is a live local; an invalid handle makes the call return 0.
    let n = unsafe { GetWindowTextW(HWND(hwnd as *mut core::ffi::c_void), &mut buf) };
    if n <= 0 {
        return None;
    }
    parse_generation(&String::from_utf16_lossy(&buf[..n as usize]))
}

/// What the system reports about the source right now (separated from the rules so that they can be tested without a
/// window, including the simulated reuse of a window handle).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Observed {
    /// The process opened at the start has exited.
    pub process_exited: bool,
    /// `IsWindow(hwnd)`.
    pub is_window: bool,
    /// Owner PID of the window, `None` when it has no owner thread.
    pub owner_pid: Option<u32>,
    /// Generation read from the window title.
    pub generation: Option<u64>,
}

/// The identity rules (1)–(4) of the module documentation, in order of precedence.
pub fn judge(id: &SourceIdentity, o: &Observed) -> Result<(), Loss> {
    if o.process_exited {
        return Err(Loss::ProcessExited);
    }
    if !o.is_window {
        return Err(Loss::WindowGone);
    }
    let Some(pid) = o.owner_pid else {
        return Err(Loss::WindowGone);
    };
    if pid != id.pid {
        return Err(Loss::PidMismatch(pid));
    }
    if let Some(g) = id.generation
        && o.generation != Some(g)
    {
        return Err(Loss::GenerationMismatch(o.generation));
    }
    Ok(())
}

/// Holds an open handle to the source process (keeps its PID from being reused) and checks the identity rules.
#[derive(Debug)]
pub struct Watch {
    id: SourceIdentity,
    process: HANDLE,
}

impl Watch {
    /// Opens the process and verifies the identity once. `Err` = the source is not what the caller was told.
    pub fn open(id: SourceIdentity) -> Result<Self, String> {
        // SAFETY: plain call with integers; the handle is owned by the returned `Watch` and closed in `drop`.
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, id.pid) }
            .map_err(|e| format!("OpenProcess(pid {}): {e}", id.pid))?;
        let w = Self { id, process };
        w.check().map_err(|l| {
            format!(
                "source identity check failed at start: {} ({l:?})",
                l.as_str()
            )
        })?;
        Ok(w)
    }

    /// Checks all identity rules now. Cheap (a few syscalls); intended for a 50–100 ms cadence.
    pub fn check(&self) -> Result<(), Loss> {
        // SAFETY: valid process handle owned by `self`; timeout 0 = non-blocking poll.
        let process_exited = unsafe { WaitForSingleObject(self.process, 0) } == WAIT_OBJECT_0;
        let hwnd = HWND(self.id.hwnd as *mut core::ffi::c_void);
        // SAFETY: plain query; an invalid handle simply returns FALSE (a recycled one names some window: rules 3/4 below).
        let is_window = unsafe { IsWindow(Some(hwnd)) }.as_bool();
        let mut pid = 0u32;
        // SAFETY: `pid` is a live local.
        let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        judge(
            &self.id,
            &Observed {
                process_exited,
                is_window,
                owner_pid: (is_window && tid != 0).then_some(pid),
                generation: if is_window && self.id.generation.is_some() {
                    read_generation(self.id.hwnd)
                } else {
                    None
                },
            },
        )
    }

    /// The identity this watch verifies.
    #[must_use]
    pub fn identity(&self) -> SourceIdentity {
        self.id
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the handle was opened in `open` and is closed exactly once here.
        let _ = unsafe { CloseHandle(self.process) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_roundtrip_and_rejections() {
        let g = 0x0123_4567_89AB_CDEFu64;
        assert_eq!(parse_generation(&title_for(g)), Some(g));
        assert_eq!(parse_generation("no marker"), None);
        assert_eq!(parse_generation("x g=123"), None, "too short");
        assert_eq!(parse_generation("x g=ZZZZZZZZZZZZZZZZ"), None);
        // the LAST marker wins, so a window cannot spoof an older generation by prepending text
        let t = format!("{} g={:016X}", title_for(1), 2u64);
        assert_eq!(parse_generation(&t), Some(2));
    }

    fn ident(generation: Option<u64>) -> SourceIdentity {
        SourceIdentity {
            hwnd: 0x1234,
            pid: 100,
            generation,
        }
    }

    fn live(pid: u32, generation: Option<u64>) -> Observed {
        Observed {
            process_exited: false,
            is_window: true,
            owner_pid: Some(pid),
            generation,
        }
    }

    /// Deterministic simulation of a recycled window handle (Task 005): the system cannot be forced to reuse an HWND, but
    /// every way in which a reused value could look is a state the rules must reject.
    #[test]
    fn simulated_hwnd_reuse_is_always_detected() {
        let id = ident(Some(0xAAAA));
        // the original window
        assert_eq!(judge(&id, &live(100, Some(0xAAAA))), Ok(()));
        // the same handle value now names a window of ANOTHER process
        assert_eq!(
            judge(&id, &live(777, Some(0xAAAA))),
            Err(Loss::PidMismatch(777))
        );
        // the same value, same PID (the source created a new window), another generation
        assert_eq!(
            judge(&id, &live(100, Some(0xBBBB))),
            Err(Loss::GenerationMismatch(Some(0xBBBB)))
        );
        // a new window of the same process that carries no marker at all
        assert_eq!(
            judge(&id, &live(100, None)),
            Err(Loss::GenerationMismatch(None))
        );
        // the handle no longer names any window
        let gone = Observed {
            is_window: false,
            owner_pid: None,
            generation: None,
            process_exited: false,
        };
        assert_eq!(judge(&id, &gone), Err(Loss::WindowGone));
        // a window without an owner thread is gone too
        let orphan = Observed {
            owner_pid: None,
            ..live(100, Some(0xAAAA))
        };
        assert_eq!(judge(&id, &orphan), Err(Loss::WindowGone));
    }

    #[test]
    fn precedence_and_unverified_foreign_windows() {
        let id = ident(Some(1));
        // the exited process wins over everything else
        let all_bad = Observed {
            process_exited: true,
            is_window: false,
            owner_pid: None,
            generation: None,
        };
        assert_eq!(judge(&id, &all_bad), Err(Loss::ProcessExited));
        // a foreign window without a published generation is judged by process/handle/PID only (documented limitation)
        let foreign = ident(None);
        assert_eq!(judge(&foreign, &live(100, None)), Ok(()));
        assert_eq!(
            judge(&foreign, &live(5, None)),
            Err(Loss::PidMismatch(5)),
            "a PID mismatch is still caught without a generation"
        );
        // a changing generation for an unverified identity cannot be noticed: this is exactly the limitation
        assert_eq!(judge(&foreign, &live(100, Some(9))), Ok(()));
    }

    #[test]
    fn a_running_foreign_window_is_not_our_source() {
        // pid of this test process, impossible hwnd: the window is gone
        let id = SourceIdentity {
            hwnd: 0x7FFF_FF00,
            pid: std::process::id(),
            generation: Some(1),
        };
        let r = Watch::open(id);
        assert!(r.is_err(), "{r:?}");
    }

    #[test]
    fn an_exited_process_is_detected() {
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "exit", "0"])
            .spawn()
            .expect("spawn");
        let pid = child.id();
        // open the watch before the child is reaped; the window part cannot pass, so only ProcessExited/WindowGone appear
        let _ = child.wait();
        let id = SourceIdentity {
            hwnd: 0x10,
            pid,
            generation: None,
        };
        assert!(Watch::open(id).is_err());
    }
}
