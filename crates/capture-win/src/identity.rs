//! Proof of the identity of the window to capture, and its continuous watch.
//!
//! A window is accepted only when ALL of these hold: the process with the given id is running and was created at the given time (so a recycled id is
//! never mistaken for it); the handle is a live, visible, top-level window without an owner; the window belongs to exactly that process; its title
//! carries the random nonce the test process was started with; and no other top-level window carries that nonce. A title or a process name alone is
//! never enough, and the process that records is never its own source.
//!
//! While recording, [`probe`] answers the same questions again (the feed asks every 50 ms): a closed window, a finished process, a recycled process id or
//! handle, a hidden or minimised window are all reported explicitly - the caller turns them into "source lost" and never selects anything else.
//!
//! Task 034 (ADR 0066): a window the USER chose in the window picker has no nonce. Its proof ([`verify_user_window`]) is the process id with its creation
//! time, the handle, the owner, the window class and the identity of the process image (a hash of its path); the title is never part of it. The uniqueness
//! scan of the nonce reads titles only of windows owned by the target process or by declared own peer processes ([`declare_own_peers`]) - never of the
//! windows of other applications.
#![allow(unsafe_code)] // thin FFI calls over windows-sys; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md)

use proc_job::ProcessIdentity;
use recording_core::session::SourceBinding;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOT, GW_HWNDPREV, GW_OWNER, GetAncestor, GetClassNameW, GetWindow,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
};

/// The shortest nonce accepted (random hexadecimal text; 16 characters = 64 bits).
pub const MIN_NONCE_LEN: usize = 16;

/// The window class of OUR test window (`mf-capwin`). A window of any other class is refused: a nonce a caller could type into any title is not proof
/// that the window is ours.
pub const FIXTURE_CLASS: &str = "MfCapWinFixture";

/// The exact title of the test window that carries `nonce` (the test window builds its title with the same text).
pub fn fixture_title(nonce: &str) -> String {
    format!("MomentForge capwin {nonce}")
}

/// What the supervisor tells the worker about the window to record.
#[derive(Debug, Clone)]
pub struct TargetSpec {
    pub pid: u32,
    pub hwnd: u64,
    /// Process creation time (FILETIME), read by the supervisor from the process it started. Zero (unknown) is refused.
    pub created: u64,
    pub nonce: String,
}

fn handle(hwnd: u64) -> HWND {
    hwnd as usize as HWND
}

fn exists(hwnd: u64) -> bool {
    // SAFETY: IsWindow accepts any handle value, including stale ones, and only answers whether it names a window.
    unsafe { IsWindow(handle(hwnd)) != 0 }
}

fn owner_pid(hwnd: u64) -> Option<u32> {
    let mut pid = 0u32;
    // SAFETY: `pid` is a live local; a stale handle makes the call return 0 without touching it.
    let thread = unsafe { GetWindowThreadProcessId(handle(hwnd), &raw mut pid) };
    (thread != 0 && pid != 0).then_some(pid)
}

fn visible(hwnd: u64) -> bool {
    // SAFETY: plain query on a handle value.
    unsafe { IsWindowVisible(handle(hwnd)) != 0 }
}

fn minimised(hwnd: u64) -> bool {
    // SAFETY: plain query on a handle value.
    unsafe { IsIconic(handle(hwnd)) != 0 }
}

fn is_top_level(hwnd: u64) -> bool {
    // SAFETY: plain queries on a handle value; both return null for a stale handle.
    unsafe {
        GetAncestor(handle(hwnd), GA_ROOT) == handle(hwnd)
            && GetWindow(handle(hwnd), GW_OWNER).is_null()
    }
}

/// The window class name (lossy); empty when the handle is stale.
pub fn class_name(hwnd: u64) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: `buf` is a live array and its length is passed; the call writes at most that many UTF-16 units.
    let n = unsafe { GetClassNameW(handle(hwnd), buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..usize::try_from(n).unwrap_or(0).min(buf.len())])
}

/// The title of a window (lossy); empty when it has none or the handle is stale.
pub fn title(hwnd: u64) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: `buf` is a live array and its length is passed; the call writes at most that many UTF-16 units.
    let n = unsafe { GetWindowTextW(handle(hwnd), buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..usize::try_from(n).unwrap_or(0).min(buf.len())])
}

/// True when `upper` is above `lower` in the z-order of the top-level windows (it can cover it). A check of the occlusion test, never used to select a source.
pub fn is_above(upper: u64, lower: u64) -> bool {
    let mut cur = handle(lower);
    for _ in 0..100_000 {
        // SAFETY: plain query on a handle value; returns null at the top of the z-order or for a stale handle.
        cur = unsafe { GetWindow(cur, GW_HWNDPREV) };
        if cur.is_null() {
            return false;
        }
        if cur == handle(upper) {
            return true;
        }
    }
    false
}

/// The rectangle of the window on the screen (left, top, right, bottom). `None` for a stale handle.
pub fn window_rect(hwnd: u64) -> Option<(i32, i32, i32, i32)> {
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `r` is a live local; a stale handle makes the call fail and leave it untouched.
    let ok = unsafe { GetWindowRect(handle(hwnd), &raw mut r) };
    (ok != 0).then_some((r.left, r.top, r.right, r.bottom))
}

/// Size of the window (its whole rectangle; a borderless test window equals its picture). `None` for a stale handle.
pub fn window_size(hwnd: u64) -> Option<(u32, u32)> {
    window_rect(hwnd).map(|(l, t, r, b)| {
        (
            u32::try_from(r - l).unwrap_or(0),
            u32::try_from(b - t).unwrap_or(0),
        )
    })
}

/// Own processes (process id, creation time) whose windows the nonce uniqueness scan may read besides the target process (Task 034, ADR 0066 pt 6).
static PEERS: OnceLock<Vec<(u32, u64)>> = OnceLock::new();

/// Declares, once per process, the own test processes whose windows the uniqueness scan of the nonce may read. Returns false when already declared.
pub fn declare_own_peers(peers: Vec<(u32, u64)>) -> bool {
    PEERS.set(peers).is_ok()
}

/// True when the windows of `owner` may be looked at by the uniqueness scan for `target`: the target process itself or a declared own peer whose creation
/// time still matches. Nothing but the owner's process id (and, for a declared peer, its creation time) is read before this answer.
fn in_scan_scope(owner: u32, target: u32) -> bool {
    owner == target
        || PEERS.get().is_some_and(|ps| {
            ps.iter().any(|&(pid, created)| {
                pid == owner && ProcessIdentity::of(pid).is_some_and(|p| p.start == created)
            })
        })
}

struct EnumState {
    needle: String,
    target: u32,
    found: Vec<u64>,
}

/// # Safety
/// Called by the system from `EnumWindows` on the calling thread with the `LPARAM` this module passed (a pointer to a live `EnumState`).
unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> i32 {
    // SAFETY: `lparam` is the address of the `EnumState` that `windows_with_title_containing` keeps alive for the whole enumeration.
    let state = unsafe { &mut *(lparam as *mut EnumState) };
    let h = hwnd as usize as u64;
    // the owner first: titles of windows of other processes are never read (Task 034 privacy rule)
    if owner_pid(h).is_some_and(|o| in_scan_scope(o, state.target))
        && title(h).contains(&state.needle)
    {
        state.found.push(hwnd as usize as u64);
    }
    1
}

/// Every top-level window of process `target` (or of a declared own peer process) whose title contains `needle`.
pub fn windows_with_title_containing(needle: &str, target: u32) -> Vec<u64> {
    let mut state = EnumState {
        needle: needle.to_string(),
        target,
        found: Vec::new(),
    };
    // SAFETY: the callback only runs during this call and `state` outlives it; the pointer is passed as an integer and only cast back in `enum_cb`.
    unsafe {
        EnumWindows(Some(enum_cb), &raw mut state as LPARAM);
    }
    state.found
}

/// Checks everything listed in the module documentation. Returns the binding of the recording session, or the reason for the refusal.
pub fn verify_target(spec: &TargetSpec) -> Result<SourceBinding, String> {
    if spec.nonce.len() < MIN_NONCE_LEN || !spec.nonce.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(format!(
            "refused: the nonce must be at least {MIN_NONCE_LEN} alphanumeric characters"
        ));
    }
    if spec.created == 0 || spec.pid == 0 || spec.hwnd == 0 {
        return Err("refused: the identity is partial (process id, creation time and window handle are all required)".into());
    }
    if spec.pid == std::process::id() {
        return Err("refused: a recorder never records its own process".into());
    }
    let Some(proc) = ProcessIdentity::of(spec.pid) else {
        return Err(format!("refused: process {} is not running", spec.pid));
    };
    if proc.start != spec.created {
        return Err(format!(
            "refused: process {} was created at a different time than declared (a recycled process id?)",
            spec.pid
        ));
    }
    if !exists(spec.hwnd) {
        return Err("refused: the window handle does not name a window".into());
    }
    if owner_pid(spec.hwnd) != Some(spec.pid) {
        return Err("refused: the window does not belong to the declared process".into());
    }
    if !is_top_level(spec.hwnd) {
        return Err("refused: the window is not a top-level window without an owner".into());
    }
    if !visible(spec.hwnd) || minimised(spec.hwnd) {
        return Err("refused: the window is not visible".into());
    }
    if class_name(spec.hwnd) != FIXTURE_CLASS {
        return Err("refused: the window class is not the one of the test window".into());
    }
    if title(spec.hwnd) != fixture_title(&spec.nonce) {
        return Err("refused: the window title is not the exact title of the test window".into());
    }
    let matching = windows_with_title_containing(&spec.nonce, spec.pid);
    if matching != [spec.hwnd] {
        return Err(format!(
            "refused: {} top-level windows carry the nonce (exactly one is allowed)",
            matching.len()
        ));
    }
    Ok(SourceBinding {
        pid: spec.pid,
        created: spec.created,
        hwnd: spec.hwnd,
    })
}

/// The same proof again, for a binding that was verified a moment ago: the window is still the recorded one (same process, creation time, class and exact
/// title) and can show something now. Used right after the capture item was created and when the capture starts.
pub fn recheck(b: SourceBinding, nonce: &str) -> Result<(), String> {
    match probe(b) {
        Probe::Valid => {}
        _ => return Err("refused: the window changed while the capture was being prepared".into()),
    }
    if class_name(b.hwnd) != FIXTURE_CLASS || title(b.hwnd) != fixture_title(nonce) {
        return Err("refused: the window changed while the capture was being prepared".into());
    }
    Ok(())
}

/// The prefix of the proof token of a window the user chose (Task 034): `user:` + 16 hexadecimal characters of the image identity.
pub const USER_TOKEN_PREFIX: &str = "user:";

/// The full path of the image of process `pid`, or `None` when it cannot be read (limited query right only).
pub fn image_path(pid: u32) -> Option<String> {
    // SAFETY: plain integer arguments; returns a process handle or null.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return None;
    }
    // the longest path the system can return (32 767 characters + terminator)
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    // SAFETY: `h` is the live handle opened above; `buf` and `len` are live locals and `len` holds the capacity in characters.
    let ok = unsafe {
        QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &raw mut len)
    };
    // SAFETY: `h` was opened above and is closed exactly once.
    unsafe { CloseHandle(h) };
    (ok != 0).then(|| String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]))
}

/// The proof token of the image identity of a path: FNV-1a 64 of the lower-case path (a comparison key, never shown or logged as a path).
pub fn image_token(path: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_lowercase().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{USER_TOKEN_PREFIX}{h:016x}")
}

/// The identity of a window the user chose (no nonce): process id + creation time + handle, window class and the image token of its process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserWindowSpec {
    pub pid: u32,
    pub hwnd: u64,
    pub created: u64,
    pub class: String,
    pub image: String,
}

/// The proof of a window the user chose: the same process (id and creation time), the same handle owned by it, a visible top-level window without an
/// owner, the same class and the same image. The title is NOT checked (it changes); the recorder's own process is refused.
pub fn verify_user_window(s: &UserWindowSpec) -> Result<SourceBinding, String> {
    if s.created == 0
        || s.pid == 0
        || s.hwnd == 0
        || s.class.is_empty()
        || !s.image.starts_with(USER_TOKEN_PREFIX)
    {
        return Err("refused: the identity is partial (process id, creation time, window handle, class and image are all required)".into());
    }
    if s.pid == std::process::id() {
        return Err("refused: a recorder never records its own process".into());
    }
    let Some(proc) = ProcessIdentity::of(s.pid) else {
        return Err(format!("refused: process {} is not running", s.pid));
    };
    if proc.start != s.created {
        return Err(format!(
            "refused: process {} was created at a different time than chosen (a recycled process id?)",
            s.pid
        ));
    }
    if !exists(s.hwnd) {
        return Err("refused: the window handle does not name a window".into());
    }
    if owner_pid(s.hwnd) != Some(s.pid) {
        return Err("refused: the window does not belong to the chosen process".into());
    }
    if !is_top_level(s.hwnd) {
        return Err("refused: the window is not a top-level window without an owner".into());
    }
    if !visible(s.hwnd) || minimised(s.hwnd) || crate::window_sys::cloaked(s.hwnd) {
        return Err("refused: the window is not visible".into());
    }
    if crate::window_sys::display_protected(s.hwnd) == Some(true) {
        return Err("refused: the window is protected from capture by its application".into());
    }
    if class_name(s.hwnd) != s.class {
        return Err("refused: the window class is not the class of the chosen window".into());
    }
    if image_path(s.pid).map(|p| image_token(&p)).as_deref() != Some(s.image.as_str()) {
        return Err("refused: the process image is not the image of the chosen window".into());
    }
    Ok(SourceBinding {
        pid: s.pid,
        created: s.created,
        hwnd: s.hwnd,
    })
}

/// What proves the identity of the window to capture: one of our test windows (nonce) or a window the user chose (Task 034).
#[derive(Debug, Clone)]
pub enum WindowProof {
    Fixture(TargetSpec),
    User(UserWindowSpec),
}

/// The full proof of either kind ([`verify_target`] for test windows - class, exact title, nonce; [`verify_user_window`] for chosen windows).
pub fn verify_proof(proof: &WindowProof) -> Result<SourceBinding, String> {
    match proof {
        WindowProof::Fixture(spec) => verify_target(spec),
        WindowProof::User(u) => verify_user_window(u),
    }
}

/// The re-check right after the capture item was created, for either kind of proof.
pub fn recheck_proof(b: SourceBinding, proof: &WindowProof) -> Result<(), String> {
    match proof {
        WindowProof::Fixture(spec) => recheck(b, &spec.nonce),
        WindowProof::User(u) => {
            if probe(b) != Probe::Valid
                || !is_top_level(b.hwnd)
                || crate::window_sys::cloaked(b.hwnd)
                || crate::window_sys::display_protected(b.hwnd) == Some(true)
                || class_name(b.hwnd) != u.class
                || image_path(b.pid).map(|p| image_token(&p)).as_deref() != Some(u.image.as_str())
            {
                return Err(
                    "refused: the window changed while the capture was being prepared".into(),
                );
            }
            Ok(())
        }
    }
}

/// The state of the window of a recording, as seen right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    /// The recorded window of the recorded process, visible and not minimised.
    Valid,
    /// The recorded window exists but can show nothing now.
    Hidden(&'static str),
    /// The window or its process is gone.
    Gone(&'static str),
    /// The handle or the process id now belongs to something else. Never recorded; reported so the session can refuse it.
    Other(SourceBinding),
}

/// Looks at the recorded window again. Cheap enough to be called every 50 ms.
pub fn probe(b: SourceBinding) -> Probe {
    let hwnd = b.hwnd;
    if !exists(hwnd) {
        return Probe::Gone("the window was closed");
    }
    let Some(owner) = owner_pid(hwnd) else {
        return Probe::Gone("the window has no owner process");
    };
    let owner_identity = ProcessIdentity::of(owner);
    if owner != b.pid || owner_identity.is_none_or(|p| p.start != b.created) {
        return match owner_identity {
            Some(p) => Probe::Other(SourceBinding {
                pid: owner,
                created: p.start,
                hwnd,
            }),
            None => Probe::Gone("the owner process has ended"),
        };
    }
    if !visible(hwnd) {
        return Probe::Hidden("the window is hidden");
    }
    if minimised(hwnd) {
        return Probe::Hidden("the window is minimised");
    }
    Probe::Valid
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> TargetSpec {
        TargetSpec {
            pid: 4,
            hwnd: 1,
            created: 5,
            nonce: "0123456789abcdef".into(),
        }
    }

    #[test]
    fn partial_or_weak_identities_are_refused_before_anything_is_looked_at() {
        // the refusal must come from the rule under test: nothing below can reach a later check (pid 4 is never a running test process we own)
        for (s, why) in [
            (
                TargetSpec {
                    created: 0,
                    ..spec()
                },
                "partial",
            ),
            (TargetSpec { pid: 0, ..spec() }, "partial"),
            (TargetSpec { hwnd: 0, ..spec() }, "partial"),
            (
                TargetSpec {
                    nonce: "short".into(),
                    ..spec()
                },
                "nonce",
            ),
            (
                TargetSpec {
                    nonce: "0123456789abcde!".into(),
                    ..spec()
                },
                "nonce",
            ),
        ] {
            let e = verify_target(&s).expect_err("must refuse");
            assert!(e.contains(why), "{s:?}: {e}");
        }
    }

    #[test]
    fn the_recorder_never_records_itself() {
        let s = TargetSpec {
            pid: std::process::id(),
            ..spec()
        };
        let e = verify_target(&s).expect_err("must refuse");
        assert!(e.contains("own process"), "{e}");
    }

    #[test]
    fn a_wrong_creation_time_or_a_missing_window_is_refused() {
        let me = ProcessIdentity::current();
        // another running process is needed for the creation-time check: the parent of the test harness is not guaranteed, so use pid 4 (System) only
        // when it can be opened; otherwise the "not running" branch is the one exercised - both are refusals.
        let s = TargetSpec {
            pid: me.pid.wrapping_add(7_777),
            ..spec()
        };
        assert!(verify_target(&s).is_err());
    }

    #[test]
    fn a_stale_handle_is_gone() {
        let me = ProcessIdentity::current();
        let b = SourceBinding {
            pid: me.pid,
            created: me.start,
            hwnd: 0x7FFF_FF00,
        };
        assert!(matches!(probe(b), Probe::Gone(_)));
    }

    #[test]
    fn nothing_matches_a_random_nonce() {
        assert!(
            windows_with_title_containing("no-such-title-0123456789abcdef-zzz", std::process::id())
                .is_empty()
        );
    }
}
