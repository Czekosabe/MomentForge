//! `mf-hotkey-post` (Task 035, L-260) - TEST TOOL ONLY: never started by the product and not part of a product distribution (the product
//! executable is `mf-library`). It posts ONE `WM_HOTKEY` to the registrar thread of an `mf-library` under test, to exercise the HANDLING path of
//! a hotkey - not a physical key press.
//!
//! Usage: `mf-hotkey-post <pid> <thread> <id> <lparam>`. Before posting it verifies, in this order, and refuses otherwise:
//! 1. the target is not this process;
//! 2. the target process can be opened for a limited query and is alive;
//! 3. its image is `mf-library.exe` in the SAME directory as this tool (the build or frozen directory under test), not any other program and
//!    not a MomentForge installed elsewhere;
//! 4. it was started by the same parent process as this tool (the test driver), and that parent is alive and not younger than the target or
//!    this tool (a reused parent id is not taken for the driver) - an own process of the test, not any running MomentForge;
//! 5. the thread exists and belongs to that process.
//!
//! The process and thread handles stay open until after the post, so neither id can be given to another process or thread in between. The only
//! message it can post is `WM_HOTKEY`; it never sends input, installs no hook and reads no keys. Output (one line on stdout): `POSTED` (exit 0),
//! `POST-FAILED code=N` (exit 1), a usage line on stderr (exit 2), `REFUSED <reason> <detail>` (exit 3; reasons: `self`, `process`,
//! `process-ended`, `image`, `not-sibling`, `parent`, `thread-not-in-target`, `snapshot`).

#![allow(unsafe_code)] // the Win32 queries and the one post of this test tool; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md, Task 035)

use std::io::Write;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, LPARAM, WAIT_TIMEOUT, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetProcessIdOfThread, GetProcessTimes, OpenProcess,
    OpenThread, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, THREAD_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_HOTKEY};
use windows::core::PWSTR;

/// The only program this tool posts to.
const TARGET_IMAGE: &str = "mf-library.exe";

/// Why a target was refused (the first word is a stable identifier for scripts).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Refusal {
    SelfTarget,
    Process(u32),
    ProcessEnded,
    Image(String),
    NotSibling(String),
    Parent(String),
    ThreadNotInTarget(String),
    Snapshot(u32),
}

impl Refusal {
    fn key(&self) -> &'static str {
        match self {
            Refusal::SelfTarget => "self",
            Refusal::Process(_) => "process",
            Refusal::ProcessEnded => "process-ended",
            Refusal::Image(_) => "image",
            Refusal::NotSibling(_) => "not-sibling",
            Refusal::Parent(_) => "parent",
            Refusal::ThreadNotInTarget(_) => "thread-not-in-target",
            Refusal::Snapshot(_) => "snapshot",
        }
    }
    fn line(&self) -> String {
        let detail = match self {
            Refusal::SelfTarget => "the target is this tool".to_string(),
            Refusal::Process(c) => format!("the process cannot be opened (code {c})"),
            Refusal::ProcessEnded => "the process has ended".to_string(),
            Refusal::Image(s)
            | Refusal::NotSibling(s)
            | Refusal::Parent(s)
            | Refusal::ThreadNotInTarget(s) => s.clone(),
            Refusal::Snapshot(c) => format!("the process list cannot be read (code {c})"),
        };
        format!("REFUSED {} {detail}", self.key())
    }
}

fn win32_code(e: &windows::core::Error) -> u32 {
    let h = e.code().0 as u32;
    if h & 0xFFFF_0000 == 0x8007_0000 {
        h & 0xFFFF
    } else {
        h
    }
}

/// A handle opened by this tool, closed exactly once.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by this tool (OpenProcess/OpenThread/CreateToolhelp32Snapshot), is valid and is closed exactly once here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn open_process(pid: u32) -> Result<Owned, u32> {
    // SAFETY: plain value arguments; the result is checked by the wrapper (an invalid handle is an error) and owned by `Owned`.
    unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    }
    .map(Owned)
    .map_err(|e| win32_code(&e))
}

fn is_alive(h: &Owned) -> bool {
    // SAFETY: `h` is a valid process handle opened with SYNCHRONIZE; a zero timeout only polls the state.
    unsafe { WaitForSingleObject(h.0, 0) == WAIT_TIMEOUT }
}

/// Creation time (FILETIME as u64) of a process handle; `None` when the query fails.
fn created(h: HANDLE) -> Option<u64> {
    let (mut c, mut e, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: `h` is a valid process handle with query rights (or the current-process pseudo handle); the four outputs are live locals.
    unsafe { GetProcessTimes(h, &raw mut c, &raw mut e, &raw mut k, &raw mut u) }.ok()?;
    Some((u64::from(c.dwHighDateTime) << 32) | u64::from(c.dwLowDateTime))
}

fn image_path(h: &Owned) -> Option<PathBuf> {
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    // SAFETY: `h` is a valid process handle with query rights; `buf` holds `len` UTF-16 units and the call writes at most that many.
    unsafe {
        QueryFullProcessImageNameW(
            h.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &raw mut len,
        )
    }
    .ok()?;
    Some(PathBuf::from(String::from_utf16_lossy(
        buf.get(..len as usize)?,
    )))
}

/// Parent process ids of all running processes (one Toolhelp snapshot): (pid, parent pid).
fn parents() -> Result<Vec<(u32, u32)>, u32> {
    // SAFETY: plain flags; the result is checked by the wrapper and owned by `Owned`.
    let snap = Owned(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(|e| win32_code(&e))?,
    );
    let mut e = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut out = Vec::new();
    // SAFETY: `snap` is a valid snapshot handle; `e` is a live local with dwSize set as the API requires.
    let mut ok = unsafe { Process32FirstW(snap.0, &raw mut e) }.is_ok();
    while ok && out.len() < 100_000 {
        out.push((e.th32ProcessID, e.th32ParentProcessID));
        // SAFETY: as above.
        ok = unsafe { Process32NextW(snap.0, &raw mut e) }.is_ok();
    }
    Ok(out)
}

fn same_path(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    n(a) == n(b)
}

/// Rule 4 on gathered facts: the same, known parent for both, and that parent not younger than either child (a parent id reused by a later
/// process is not the test driver).
fn check_parent(
    own_parent: Option<u32>,
    target_parent: Option<u32>,
    parent_created: Option<u64>,
    target_created: u64,
    own_created: u64,
) -> Result<(), Refusal> {
    let (Some(op), Some(tp)) = (own_parent, target_parent) else {
        return Err(Refusal::NotSibling(
            "a parent is not in the process list".into(),
        ));
    };
    if op == 0 || op != tp {
        return Err(Refusal::NotSibling(format!(
            "the target's parent {tp} is not this tool's parent {op}"
        )));
    }
    match parent_created {
        Some(pc) if pc != 0 && pc <= target_created && pc <= own_created => Ok(()),
        Some(_) => Err(Refusal::Parent(
            "the parent is younger than a child (a reused id)".into(),
        )),
        None => Err(Refusal::Parent(
            "the parent cannot be opened or has ended".into(),
        )),
    }
}

/// A verified target: the handles keep both ids reserved until the post is done.
struct Verified {
    _process: Owned,
    _thread: Owned,
    tid: u32,
}

/// Rules 1-5 (see the module comment). `expected` is the full path of `mf-library.exe` next to this tool.
fn verify(pid: u32, tid: u32, expected: &Path) -> Result<Verified, Refusal> {
    // SAFETY: no arguments; returns the id of this process.
    let own_pid = unsafe { GetCurrentProcessId() };
    if pid == own_pid {
        return Err(Refusal::SelfTarget);
    }
    let process = open_process(pid).map_err(Refusal::Process)?;
    if !is_alive(&process) {
        return Err(Refusal::ProcessEnded);
    }
    let image = image_path(&process)
        .ok_or_else(|| Refusal::Image("the image path cannot be read".into()))?;
    if !same_path(&image, expected) {
        return Err(Refusal::Image(format!(
            "the image is not {TARGET_IMAGE} of this tool's directory"
        )));
    }
    let target_created = created(process.0).ok_or(Refusal::Process(0))?;
    // SAFETY: no arguments; the pseudo handle of the current process needs no closing.
    let own_created = created(unsafe { GetCurrentProcess() })
        .ok_or_else(|| Refusal::Parent("own creation time unknown".into()))?;
    let list = parents().map_err(Refusal::Snapshot)?;
    let parent_of = |p: u32| list.iter().find(|(x, _)| *x == p).map(|(_, pp)| *pp);
    let (own_parent, target_parent) = (parent_of(own_pid), parent_of(pid));
    // the parent is kept open while its creation time is compared, so its id cannot change meaning in between
    let parent = own_parent.and_then(|pp| open_process(pp).ok());
    let parent_created = parent
        .as_ref()
        .filter(|h| is_alive(h))
        .and_then(|h| created(h.0));
    check_parent(
        own_parent,
        target_parent,
        parent_created,
        target_created,
        own_created,
    )?;
    // SAFETY: plain value arguments; the result is checked by the wrapper and owned by `Owned`.
    let thread = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, tid) }
        .map(Owned)
        .map_err(|e| {
            Refusal::ThreadNotInTarget(format!(
                "the thread cannot be opened (code {})",
                win32_code(&e)
            ))
        })?;
    // SAFETY: `thread` is a valid thread handle with limited query rights.
    let owner = unsafe { GetProcessIdOfThread(thread.0) };
    if owner != pid {
        return Err(Refusal::ThreadNotInTarget(format!(
            "the thread belongs to process {owner}"
        )));
    }
    Ok(Verified {
        _process: process,
        _thread: thread,
        tid,
    })
}

fn post(v: &Verified, id: usize, lparam: isize) -> Result<(), u32> {
    // SAFETY: plain value arguments to a thread verified above whose handle is still open; no pointers are passed.
    unsafe { PostThreadMessageW(v.tid, WM_HOTKEY, WPARAM(id), LPARAM(lparam)) }
        .map_err(|e| win32_code(&e))
}

fn parse(argv: &[String]) -> Option<(u32, u32, u16, isize)> {
    match argv {
        [pid, tid, id, lp] => Some((
            pid.parse().ok()?,
            tid.parse().ok()?,
            id.parse().ok()?,
            lp.parse::<i64>().ok()?.try_into().ok()?,
        )),
        _ => None,
    }
}

fn say(line: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{line}");
    let _ = o.flush();
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some((pid, tid, id, lparam)) = parse(&argv) else {
        eprintln!(
            "usage: mf-hotkey-post <pid> <thread> <id 0-65535> <lparam>   (test tool; posts WM_HOTKEY to an own mf-library)"
        );
        std::process::exit(2);
    };
    let expected = match std::env::current_exe() {
        Ok(p) => p.with_file_name(TARGET_IMAGE),
        Err(_) => {
            say(&Refusal::Image("this tool's own path is unknown".into()).line());
            std::process::exit(3);
        }
    };
    let v = match verify(pid, tid, &expected) {
        Ok(v) => v,
        Err(r) => {
            say(&r.line());
            std::process::exit(3);
        }
    };
    match post(&v, usize::from(id), lparam) {
        Ok(()) => say("POSTED"),
        Err(c) => {
            say(&format!("POST-FAILED code={c}"));
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expected_here() -> PathBuf {
        std::env::current_exe()
            .expect("exe")
            .with_file_name(TARGET_IMAGE)
    }

    fn current_tid() -> u32 {
        // SAFETY: no arguments; returns the id of the calling thread.
        unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }
    }

    #[test]
    fn arguments_are_four_integers_in_range() {
        let a = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert_eq!(parse(&a(&["10", "20", "3", "-5"])), Some((10, 20, 3, -5)));
        assert_eq!(parse(&a(&["10", "20", "3"])), None);
        assert_eq!(parse(&a(&["10", "20", "70000", "1"])), None, "id is a u16");
        assert_eq!(parse(&a(&["x", "20", "3", "1"])), None);
        assert_eq!(parse(&a(&["10", "20", "3", "1", "9"])), None);
    }

    #[test]
    fn the_parent_rule_needs_the_same_living_older_parent() {
        assert_eq!(check_parent(Some(8), Some(8), Some(100), 200, 300), Ok(()));
        assert_eq!(check_parent(Some(8), Some(8), Some(200), 200, 200), Ok(()));
        assert_eq!(
            check_parent(Some(8), Some(12), Some(100), 200, 300).map_err(|r| r.key()),
            Err("not-sibling")
        );
        assert_eq!(
            check_parent(None, Some(8), Some(100), 200, 300).map_err(|r| r.key()),
            Err("not-sibling")
        );
        assert_eq!(
            check_parent(Some(0), Some(0), Some(100), 200, 300).map_err(|r| r.key()),
            Err("not-sibling")
        );
        assert_eq!(
            check_parent(Some(8), Some(8), Some(250), 200, 300).map_err(|r| r.key()),
            Err("parent"),
            "a parent id reused after the target started is not the driver"
        );
        assert_eq!(
            check_parent(Some(8), Some(8), None, 200, 300).map_err(|r| r.key()),
            Err("parent")
        );
    }

    #[test]
    fn paths_compare_without_case_and_separator_differences() {
        assert!(same_path(
            Path::new(r"D:\A\b\mf-library.exe"),
            Path::new("d:/a/B/MF-LIBRARY.EXE")
        ));
        assert!(!same_path(
            Path::new(r"D:\A\copy\mf-library.exe"),
            Path::new(r"D:\A\b\mf-library.exe")
        ));
    }

    /// Real refusals by the system checks (never a post): this process, a process that is not `mf-library.exe` of the tool's directory, and
    /// a process id that does not exist.
    #[test]
    fn real_targets_that_are_not_an_own_mf_library_are_refused() {
        let me = std::process::id();
        let exp = expected_here();
        assert_eq!(
            verify(me, current_tid(), &exp).err(),
            Some(Refusal::SelfTarget)
        );
        // the parent of the test process (cargo or the test driver) is alive but is not mf-library.exe of this directory
        let list = parents().expect("snapshot");
        let parent = list
            .iter()
            .find(|(p, _)| *p == me)
            .map(|(_, pp)| *pp)
            .expect("own entry");
        match verify(parent, current_tid(), &exp) {
            Err(r) => assert!(
                matches!(r.key(), "image" | "process"),
                "the parent must be refused by the image (or be unreadable): {}",
                r.line()
            ),
            Ok(_) => panic!("the parent process was accepted as a target"),
        }
        // even when the expected image is the parent's OWN image, it is not a sibling of this process: refused by the parent rule
        if let Ok(h) = open_process(parent)
            && let Some(img) = image_path(&h)
        {
            assert_eq!(
                verify(parent, current_tid(), &img).err().map(|r| r.key()),
                Some("not-sibling")
            );
        }
        // process ids are multiples of 4: this one does not exist
        assert_eq!(
            verify(0xFFFF_FFF1, 1, &exp).err().map(|r| r.key()),
            Some("process")
        );
    }

    #[test]
    fn refusal_lines_start_with_a_stable_key() {
        for r in [
            Refusal::SelfTarget,
            Refusal::Process(5),
            Refusal::ProcessEnded,
            Refusal::Image("x".into()),
            Refusal::NotSibling("x".into()),
            Refusal::Parent("x".into()),
            Refusal::ThreadNotInTarget("x".into()),
            Refusal::Snapshot(5),
        ] {
            assert!(r.line().starts_with(&format!("REFUSED {} ", r.key())));
        }
    }
}
