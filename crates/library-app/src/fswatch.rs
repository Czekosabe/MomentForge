//! Operating-system change notifications for one folder (Task 017-U, REQ-LIB-02; reworked in Task 017-V, L-129): the only unsafe part of the
//! folder watcher.
//!
//! One thread per watched root waits for completions of an overlapped `ReadDirectoryChangesW` on a directory handle and turns the result into
//! plain [`RawEvent`]s. Everything that decides what to do with them (merging, readiness, back-off, folder lookup) is safe code in `watcher.rs`
//! and `library::watch`. No administrator rights, no service, no global setting: a directory handle opened with the ordinary share mode.
//!
//! * **Armed when `start` returns.** The first `ReadDirectoryChangesW` is issued by `start` itself, on the caller's thread; the operating system
//!   keeps the change buffer from that call on until the handle is closed (Microsoft: changes between two calls are collected in the buffer and
//!   returned by the next call). So a caller that scans the folder AFTER `start` returned cannot miss a file: it is either seen by the scan or
//!   reported by an event. (Task 017-U relied on a synchronous call made later by the thread: a change made after `start` but before the thread
//!   reached its first call was lost without a signal — diagnosis in `docs/phases/LIBRARY_EDITOR_UX.md` §15; changes between two calls were
//!   NOT lost.)
//! * **Re-armed before the result is analysed.** After a completion the thread copies the returned bytes, issues the next call at once and only
//!   then parses the copy.
//! * the buffer is fixed (64 KiB); when it overflows (success with zero bytes) or the system reports `ERROR_NOTIFY_ENUM_DIR`, the thread sends
//!   [`RawEvent::Lost`] and the caller reconciles with a scan: events are an optimisation, never the only source of truth;
//! * stopping: [`FolderWatch::stop`] signals a stop event; the thread cancels its pending call with `CancelIoEx` **and waits until the system
//!   confirms the end of the operation** before the buffer, the `OVERLAPPED` and the handle are released (cancellation is not immediate by
//!   itself). If the system does not confirm within 5 s the structures are deliberately leaked (never freed under a pending operation);
//! * if the root itself disappears (folder deleted, drive gone) the call fails: the thread sends [`RawEvent::RootLost`] and ends;
//! * the `drop_events` option (set by the test hook `MF_WATCH_TEST_DROP=1` through `WatcherOptions::from_env`, or directly by a test) makes the thread
//!   discard the content of every notification and report `Lost` instead: simulated loss of events for the LIB-WATCH-01 check; off in a normal run.

#![allow(unsafe_code)] // Win32 directory change notifications only; SAFETY comments below

use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_NOTIFY_CHANGE_CREATION,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::PCWSTR;

/// `FILE_LIST_DIRECTORY` access right.
const FILE_LIST_DIRECTORY: u32 = 0x0001;
/// Notification buffer size (a multiple of 4, DWORD aligned through `Box<[u32]>`).
const BUFFER_BYTES: usize = 64 * 1024;
/// `ERROR_OPERATION_ABORTED`: the call was cancelled.
const ERROR_OPERATION_ABORTED: u32 = 995;
/// `ERROR_NOTIFY_ENUM_DIR`: the system could not record the changes in the buffer; the folder must be enumerated again.
const ERROR_NOTIFY_ENUM_DIR: u32 = 1022;
/// How long a cancelled call may take to end before its structures are leaked instead of freed.
const CANCEL_CONFIRM_MS: u32 = 5_000;

/// What the operating system reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawEvent {
    /// A file or folder was created, written, or renamed to this path.
    Touched(PathBuf),
    /// A file or folder was deleted or renamed away from this path.
    Gone(PathBuf),
    /// Events were lost (buffer overflow): reconcile with a scan.
    Lost,
    /// The watched root itself can no longer be watched (deleted, unreachable).
    RootLost,
}

/// A running watch of one root.
#[derive(Debug)]
pub struct FolderWatch {
    /// Manual-reset event that wakes the watcher thread for stopping (raw handle value).
    stop_event: isize,
    thread: Option<JoinHandle<()>>,
}

fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn as_handle(raw: isize) -> HANDLE {
    HANDLE(raw as *mut std::ffi::c_void)
}

/// Everything a pending `ReadDirectoryChangesW` points to, plus the handles it uses. Owned by exactly one party at a time (the caller of
/// `start`, then the watcher thread). The buffer and the `OVERLAPPED` live on the heap, so moving this struct does not move them.
struct Armed {
    dir: isize,
    io_event: isize,
    recursive: bool,
    ov: ManuallyDrop<Box<OVERLAPPED>>,
    buf: ManuallyDrop<Box<[u32]>>,
    pending: bool,
}

// SAFETY: the raw handles are plain kernel object values and the pending operation is only ever touched by the single owner of this struct
// (the thread that currently holds it); it is moved once, from `start` into the watcher thread, while the operation is pending, which is fine
// for an event-signalled overlapped call (no thread affinity, no APC).
unsafe impl Send for Armed {}

impl Armed {
    fn filter() -> windows::Win32::Storage::FileSystem::FILE_NOTIFY_CHANGE {
        FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE
            | FILE_NOTIFY_CHANGE_CREATION
    }

    /// Issues the next `ReadDirectoryChangesW`. On failure returns the Win32 error code and leaves nothing pending.
    fn issue(&mut self) -> Result<(), u32> {
        **self.ov = OVERLAPPED::default();
        self.ov.hEvent = as_handle(self.io_event);
        // SAFETY: `buf` and `ov` are heap allocations that stay alive and unmoved until the operation has ended (`Drop` confirms the end, or
        // leaks them); the event handle is open; `lpBytesReturned` is NULL as required for an overlapped call; no completion routine.
        let r = unsafe {
            ReadDirectoryChangesW(
                as_handle(self.dir),
                self.buf.as_mut_ptr().cast(),
                BUFFER_BYTES as u32,
                self.recursive,
                Self::filter(),
                None,
                Some(&mut **self.ov),
                None,
            )
        };
        if r.is_err() {
            // SAFETY: plain thread-local error query right after the failed call.
            return Err(unsafe { GetLastError() }.0);
        }
        self.pending = true;
        Ok(())
    }

    /// Result of the completed call: the number of bytes written to the buffer, or the Win32 error code. Call only after the event is signalled.
    fn finish(&mut self) -> Result<u32, u32> {
        let mut n = 0u32;
        // SAFETY: the operation identified by `ov` was issued on `dir`; the event is signalled, so it has ended and `wait = false` is enough.
        let r = unsafe {
            GetOverlappedResult(as_handle(self.dir), &raw const **self.ov, &raw mut n, false)
        };
        self.pending = false;
        match r {
            Ok(()) => Ok(n),
            // SAFETY: plain thread-local error query right after the failed call.
            Err(_) => Err(unsafe { GetLastError() }.0),
        }
    }

    /// Cancels a pending call and waits for the system to confirm that it ended. `false` when it did not end in time.
    fn cancel_and_confirm(&mut self) -> bool {
        if !self.pending {
            return true;
        }
        // SAFETY: cancels exactly the operation identified by `ov` on `dir`; ERROR_NOT_FOUND (already finished) is fine and ignored.
        unsafe {
            let _ = CancelIoEx(as_handle(self.dir), Some(&raw const **self.ov));
        }
        // SAFETY: the event handle is open; waiting for the operation's completion event.
        let w = unsafe { WaitForSingleObject(as_handle(self.io_event), CANCEL_CONFIRM_MS) };
        if w == WAIT_OBJECT_0 {
            self.pending = false;
            true
        } else {
            false
        }
    }
}

impl Drop for Armed {
    fn drop(&mut self) {
        if !self.cancel_and_confirm() {
            // The system did not confirm the end of the operation: the buffer, the OVERLAPPED, the event and the directory handle may still be
            // used by it, so none of them is freed or closed (a small deliberate leak instead of memory corruption). Not reachable in the tests.
            return;
        }
        // SAFETY: the operation has ended (confirmed above or never pending), so nothing refers to the buffers or the handles any more; each
        // field is dropped / closed exactly once, here.
        unsafe {
            ManuallyDrop::drop(&mut self.buf);
            ManuallyDrop::drop(&mut self.ov);
            let _ = CloseHandle(as_handle(self.io_event));
            let _ = CloseHandle(as_handle(self.dir));
        }
    }
}

impl FolderWatch {
    /// Starts watching `root` (and everything below it when `recursive`). Events go to `tx` as `(token, event)`; `token` identifies the watch.
    ///
    /// **When this returns `Ok`, the watch is armed:** every change made from now on is reported (or, after an overflow, announced by
    /// [`RawEvent::Lost`]). A caller that needs the folder's current content scans it after this call.
    ///
    /// # Errors
    /// The directory could not be opened or the first call could not be issued (for example a location without change notifications), or the
    /// thread could not be created.
    pub fn start(
        root: &Path,
        recursive: bool,
        token: u64,
        tx: SyncSender<(u64, RawEvent)>,
        drop_events: bool,
    ) -> std::io::Result<Self> {
        let name = wide(root);
        // SAFETY: `name` is a NUL-terminated UTF-16 buffer that lives for the call; the other arguments are plain flags. The returned handle is
        // owned by the `Armed` created below (closed in its `Drop`) or closed on the error paths here.
        let dir = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .map_err(|e| std::io::Error::other(e.to_string()))?;
        let events = new_event().and_then(|io| match new_event() {
            Ok(stop) => Ok((io, stop)),
            Err(e) => {
                close(io);
                Err(e)
            }
        });
        let (io_event, stop_event) = match events {
            Ok(v) => v,
            Err(e) => {
                close(dir.0 as isize);
                return Err(e);
            }
        };
        let mut armed = Armed {
            dir: dir.0 as isize,
            io_event,
            recursive,
            ov: ManuallyDrop::new(Box::new(OVERLAPPED::default())),
            buf: ManuallyDrop::new(vec![0u32; BUFFER_BYTES / 4].into_boxed_slice()),
            pending: false,
        };
        if let Err(code) = armed.issue() {
            drop(armed); // closes the directory handle and the io event
            close(stop_event);
            return Err(std::io::Error::from_raw_os_error(code as i32));
        }
        let root = root.to_path_buf();
        let thread = std::thread::Builder::new()
            .name("mf-fswatch".into())
            .spawn(move || run(armed, &root, token, &tx, stop_event, drop_events));
        match thread {
            Ok(t) => Ok(Self {
                stop_event,
                thread: Some(t),
            }),
            Err(e) => {
                // the closure (and with it `armed`) was dropped by the failed spawn: its Drop cancelled and confirmed the pending call
                close(stop_event);
                Err(e)
            }
        }
    }

    /// Stops the watch: wakes the thread, which cancels its pending call, waits for the system's confirmation and releases everything; joins the
    /// thread and closes the stop event. Idempotent.
    pub fn stop(&mut self) {
        let Some(t) = self.thread.take() else { return };
        // SAFETY: the stop event is open until the close below.
        unsafe {
            let _ = SetEvent(as_handle(self.stop_event));
        }
        let _ = t.join();
        close(self.stop_event);
    }
}

impl Drop for FolderWatch {
    fn drop(&mut self) {
        self.stop();
    }
}

fn new_event() -> std::io::Result<isize> {
    // SAFETY: no security attributes, no name; manual-reset, initially not signalled. The caller closes the handle.
    unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
        .map(|h| h.0 as isize)
        .map_err(|e| std::io::Error::other(e.to_string()))
}

fn close(raw: isize) {
    // SAFETY: called exactly once per handle by its owner, after nothing uses it any more.
    unsafe {
        let _ = CloseHandle(as_handle(raw));
    }
}

/// Delivery of events into the bounded queue to the coordinator. A full queue never blocks the thread (it must stay able to re-arm and to stop):
/// the event is dropped and a [`RawEvent::Lost`] is owed, delivered as soon as there is room; the coordinator answers `Lost` with a reconciling
/// scan, so nothing dropped here is lost for good.
struct Outbox<'a> {
    tx: &'a SyncSender<(u64, RawEvent)>,
    token: u64,
    owed_lost: bool,
}

impl Outbox<'_> {
    /// `false` when the receiver is gone (the coordinator ended): the thread should end too.
    fn pay_debt(&mut self) -> bool {
        if self.owed_lost {
            match self.tx.try_send((self.token, RawEvent::Lost)) {
                Ok(()) => self.owed_lost = false,
                Err(TrySendError::Full(_)) => {}
                Err(TrySendError::Disconnected(_)) => return false,
            }
        }
        true
    }

    fn send(&mut self, ev: RawEvent) -> bool {
        if !self.pay_debt() {
            return false;
        }
        match self.tx.try_send((self.token, ev)) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.owed_lost = true; // this event is dropped; a reconciling scan will find what it announced
                true
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    /// An event that must not be dropped (the root is gone): waits for room, but gives up when the watch is being stopped.
    fn send_final(&self, ev: RawEvent, stop_event: isize) {
        let mut item = (self.token, ev);
        loop {
            match self.tx.try_send(item) {
                Ok(()) | Err(TrySendError::Disconnected(_)) => return,
                Err(TrySendError::Full(back)) => item = back,
            }
            // SAFETY: the stop event stays open until `FolderWatch::stop` has joined this thread.
            if unsafe { WaitForSingleObject(as_handle(stop_event), 50) } == WAIT_OBJECT_0 {
                return;
            }
        }
    }
}

fn run(
    mut armed: Armed,
    root: &Path,
    token: u64,
    tx: &SyncSender<(u64, RawEvent)>,
    stop_event: isize,
    drop_events: bool,
) {
    let waits = [as_handle(armed.io_event), as_handle(stop_event)];
    let mut out = Outbox {
        tx,
        token,
        owed_lost: false,
    };
    loop {
        // while a `Lost` is owed the wait is short, so that it is delivered even if the folder stays quiet
        let timeout = if out.owed_lost { 250 } else { INFINITE };
        // SAFETY: both handles are open for the whole loop (the stop event until `FolderWatch::stop` has joined this thread).
        let w = unsafe { WaitForMultipleObjects(&waits, false, timeout) };
        if w == WAIT_TIMEOUT {
            if !out.pay_debt() {
                return;
            }
            continue;
        }
        if w != WAIT_OBJECT_0 {
            // the stop event (WAIT_OBJECT_0 + 1) or a failed wait: leave; dropping `armed` cancels and confirms the pending call
            if w.0 != WAIT_OBJECT_0.0 + 1 {
                out.send_final(RawEvent::RootLost, stop_event);
            }
            return;
        }
        let result = armed.finish();
        let lost = match result {
            Ok(0) => true,
            Ok(_) => drop_events,
            Err(ERROR_NOTIFY_ENUM_DIR) => true,
            Err(ERROR_OPERATION_ABORTED) => return,
            Err(_) => {
                out.send_final(RawEvent::RootLost, stop_event);
                return;
            }
        };
        // copy what the system delivered, then arm the next call BEFORE anything else is done with it
        let n = result.map_or(0, |n| (n as usize).min(BUFFER_BYTES));
        // SAFETY: the call has ended and wrote `n` (<= BUFFER_BYTES) initialised bytes at the start of the buffer; no operation is pending now.
        let copy: Vec<u8> =
            unsafe { std::slice::from_raw_parts(armed.buf.as_ptr().cast::<u8>(), n) }.to_vec();
        if armed.issue().is_err() {
            out.send_final(RawEvent::RootLost, stop_event);
            return;
        }
        if lost {
            if !out.send(RawEvent::Lost) {
                return;
            }
            continue;
        }
        for ev in parse(&copy, root) {
            if !out.send(ev) {
                return;
            }
        }
    }
}

/// Number of kernel handles of this process (tests only: leak checks of the watcher). A failed reading is an error, never a number.
#[cfg(test)]
pub(crate) fn process_handle_count() -> std::io::Result<u32> {
    // SAFETY: no arguments; returns the pseudo handle of the current process, which is never closed.
    handle_count_of(unsafe { windows::Win32::System::Threading::GetCurrentProcess() })
}

#[cfg(test)]
fn handle_count_of(process: HANDLE) -> std::io::Result<u32> {
    let mut n = 0u32;
    // SAFETY: the system checks the handle (an invalid one is reported as an error); `n` is a live u32.
    unsafe { windows::Win32::System::Threading::GetProcessHandleCount(process, &raw mut n) }
        .map_err(|e| std::io::Error::other(format!("GetProcessHandleCount: {e}")))?;
    Ok(n)
}

/// Decodes a notification buffer (a chain of FILE_NOTIFY_INFORMATION records) into events. Bounds-checked: a malformed record ends the parse.
fn parse(bytes: &[u8], root: &Path) -> Vec<RawEvent> {
    const HEADER: usize = std::mem::size_of::<u32>() * 3; // NextEntryOffset, Action, FileNameLength
    let _ = std::mem::size_of::<FILE_NOTIFY_INFORMATION>();
    let mut out = Vec::new();
    let mut off = 0usize;
    loop {
        if off + HEADER > bytes.len() {
            break;
        }
        let rd =
            |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
        let next = rd(off) as usize;
        let action = rd(off + 4);
        let name_len = rd(off + 8) as usize;
        let start = off + HEADER;
        if !name_len.is_multiple_of(2) || start + name_len > bytes.len() {
            break;
        }
        let units: Vec<u16> = bytes[start..start + name_len]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        let rel = String::from_utf16_lossy(&units);
        let path = root.join(rel);
        // 1 added, 2 removed, 3 modified, 4 renamed-old-name, 5 renamed-new-name
        match action {
            1 | 3 | 5 => out.push(RawEvent::Touched(path)),
            2 | 4 => out.push(RawEvent::Gone(path)),
            _ => {}
        }
        if next == 0 {
            break;
        }
        off += next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;
    use std::time::Duration;

    fn record(next: u32, action: u32, name: &str) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut v = Vec::new();
        v.extend_from_slice(&next.to_le_bytes());
        v.extend_from_slice(&action.to_le_bytes());
        v.extend_from_slice(&((units.len() * 2) as u32).to_le_bytes());
        for u in units {
            v.extend_from_slice(&u.to_le_bytes());
        }
        v
    }

    #[test]
    fn parses_chained_records_and_survives_garbage() {
        let a = record(0, 1, "a.mp4");
        let mut first = record(0, 4, "old.mp4");
        let next = first.len() as u32;
        first[0..4].copy_from_slice(&next.to_le_bytes());
        let mut buf = first;
        buf.extend(record(0, 5, "sub\\new.mp4"));
        let ev = parse(&buf, Path::new("C:\\r"));
        assert_eq!(
            ev,
            vec![
                RawEvent::Gone(PathBuf::from("C:\\r\\old.mp4")),
                RawEvent::Touched(PathBuf::from("C:\\r\\sub\\new.mp4"))
            ]
        );
        assert_eq!(
            parse(&a, Path::new("C:\\r")),
            vec![RawEvent::Touched(PathBuf::from("C:\\r\\a.mp4"))]
        );
        // truncated name and odd length: no panic, no event
        assert!(parse(&a[..a.len() - 3], Path::new("C:\\r")).is_empty());
        assert!(parse(&[0xFF; 7], Path::new("C:\\r")).is_empty());
        let mut odd = record(0, 1, "x");
        odd[8] = 3;
        assert!(parse(&odd, Path::new("C:\\r")).is_empty());
    }

    // ---- Task 017-V (L-129) diagnosis: what does the operating system itself guarantee? Raw synchronous calls, no FolderWatch involved. ----

    /// Opens `dir` for change notifications exactly like `FolderWatch::start` (test helper for the diagnosis below).
    fn raw_open(dir: &Path) -> isize {
        let name = wide(dir);
        // SAFETY: NUL-terminated UTF-16 buffer alive for the call; plain flags; the handle is closed by the caller of this helper.
        let h = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
        }
        .unwrap();
        h.0 as isize
    }

    /// One synchronous `ReadDirectoryChangesW` call; returns the names of the records it delivered.
    fn raw_read(h: isize, buf: &mut [u32]) -> (u32, Vec<String>) {
        let mut returned = 0u32;
        let filter =
            FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
        // SAFETY: `buf` and `returned` are live for the whole synchronous call; no OVERLAPPED and no completion routine.
        let r = unsafe {
            ReadDirectoryChangesW(
                HANDLE(h as *mut std::ffi::c_void),
                buf.as_mut_ptr().cast(),
                (buf.len() * 4) as u32,
                true,
                filter,
                Some(&mut returned),
                None,
                None,
            )
        };
        assert!(r.is_ok(), "raw call failed");
        // SAFETY: the OS wrote `returned` initialised bytes at the start of `buf`.
        let bytes =
            unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), returned as usize) };
        let names = parse(bytes, Path::new(""))
            .into_iter()
            .map(|e| match e {
                RawEvent::Touched(p) | RawEvent::Gone(p) => p.to_string_lossy().into_owned(),
                _ => String::new(),
            })
            .collect();
        (returned, names)
    }

    fn scratch_path(tag: &str, pid: u32) -> PathBuf {
        std::env::temp_dir().join(format!("mf-fswatch-{tag}-{pid}"))
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = scratch_path(tag, std::process::id());
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// L-129 diagnosis D1 (documentation of OS behaviour, not of our code): a change made after the handle was opened but BEFORE the first
    /// call is not reported (the buffer is created by the first call); changes made after that call started are.
    #[test]
    fn os_semantics_changes_before_the_first_call_are_not_reported() {
        let dir = scratch("d1");
        let h = raw_open(&dir);
        std::fs::write(dir.join("before.mp4"), b"x").unwrap();
        let t = std::thread::spawn(move || {
            let mut buf = vec![0u32; 16 * 1024];
            raw_read(h, &mut buf).1
        });
        std::thread::sleep(Duration::from_millis(300));
        std::fs::write(dir.join("after.mp4"), b"x").unwrap();
        let names = t.join().unwrap();
        // SAFETY: the reader thread has ended; this is the only close.
        unsafe {
            let _ = CloseHandle(HANDLE(h as *mut std::ffi::c_void));
        }
        eprintln!("D1 names seen by the first call: {names:?}");
        assert!(names.iter().any(|n| n == "after.mp4"), "{names:?}");
        assert!(
            !names.iter().any(|n| n == "before.mp4"),
            "the OS reported a change from before the first call: {names:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// L-129 diagnosis D2: changes made BETWEEN two synchronous calls (the reader is busy elsewhere) are kept in the handle's buffer and
    /// delivered by the next call (Microsoft: the buffer lives as long as the handle).
    #[test]
    fn os_semantics_changes_between_two_calls_are_kept_for_the_next_call() {
        let dir = scratch("d2");
        let h = raw_open(&dir);
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let (first_tx, first_rx) = std::sync::mpsc::channel::<()>();
        let t = std::thread::spawn(move || {
            let mut buf = vec![0u32; 16 * 1024];
            let first = raw_read(h, &mut buf).1; // returns after "trigger"
            first_tx.send(()).unwrap();
            go_rx.recv().unwrap(); // not inside a call while the writer works
            let second = raw_read(h, &mut buf).1;
            (first, second)
        });
        std::thread::sleep(Duration::from_millis(300)); // the first call is running
        std::fs::write(dir.join("trigger.mp4"), b"x").unwrap();
        first_rx.recv().unwrap();
        for i in 0..20 {
            std::fs::write(dir.join(format!("between-{i}.mp4")), b"x").unwrap();
        }
        go_tx.send(()).unwrap();
        let (first, second) = t.join().unwrap();
        // SAFETY: the reader thread has ended; this is the only close.
        unsafe {
            let _ = CloseHandle(HANDLE(h as *mut std::ffi::c_void));
        }
        eprintln!(
            "D2 first call: {first:?}; second call: {} records",
            second.len()
        );
        let missing: Vec<usize> = (0..20)
            .filter(|i| !second.iter().any(|n| *n == format!("between-{i}.mp4")))
            .collect();
        assert!(missing.is_empty(), "lost between two calls: {missing:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// L-129 diagnosis D3 / WATCH-R01 at the unit level: when `start` returns the watch must already be armed, so that a file written right
    /// after it is reported (no sleep, no guess about the thread being scheduled).
    #[test]
    fn a_watch_is_armed_when_start_returns() {
        let mut lost_total = 0;
        for round in 0..20 {
            let dir = scratch(&format!("d3-{round}"));
            let (tx, rx) = sync_channel(4096);
            let mut w = FolderWatch::start(&dir, true, 1, tx, false).unwrap();
            for i in 0..10 {
                std::fs::write(dir.join(format!("f{i}.mp4")), b"x").unwrap(); // immediately: no sleep
            }
            let mut seen = std::collections::HashSet::new();
            while let Ok((_, ev)) = rx.recv_timeout(Duration::from_millis(400)) {
                if let RawEvent::Touched(p) = ev {
                    seen.insert(p);
                }
            }
            let lost = (0..10)
                .filter(|i| !seen.contains(&dir.join(format!("f{i}.mp4"))))
                .count();
            lost_total += lost;
            w.stop();
            let _ = std::fs::remove_dir_all(&dir);
        }
        eprintln!("D3 files never reported over 20 rounds x 10: {lost_total}");
        assert_eq!(
            lost_total, 0,
            "files written right after start() were not reported"
        );
    }

    /// WATCH-R02/R03 at the unit level: a consumer that does not keep up never blocks or kills the watch; what did not fit into the bounded
    /// queue is announced by `Lost` (the caller then reconciles), and the watch keeps working afterwards.
    #[test]
    fn a_full_queue_is_announced_by_lost_and_the_watch_keeps_working() {
        let dir = scratch("full");
        let (tx, rx) = sync_channel(2); // tiny on purpose
        let mut w = FolderWatch::start(&dir, true, 3, tx, false).unwrap();
        for i in 0..40 {
            std::fs::write(dir.join(format!("burst-{i}.mp4")), b"x").unwrap();
        }
        std::thread::sleep(Duration::from_millis(600)); // nobody reads: the queue is full
        let mut lost = false;
        let mut n = 0;
        while let Ok((_, ev)) = rx.recv_timeout(Duration::from_millis(1500)) {
            n += 1;
            lost |= ev == RawEvent::Lost;
            if lost {
                break;
            }
        }
        assert!(lost, "no Lost after a full queue ({n} events read)");
        // and the watch is alive: a new file after the burst is reported
        while rx.try_recv().is_ok() {}
        std::fs::write(dir.join("after-burst.mp4"), b"x").unwrap();
        let mut seen_after = false;
        while let Ok((_, ev)) = rx.recv_timeout(Duration::from_millis(1500)) {
            if ev == RawEvent::Touched(dir.join("after-burst.mp4")) {
                seen_after = true;
                break;
            }
        }
        assert!(
            seen_after,
            "the watch stopped working after the queue was full"
        );
        w.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- WATCH-R05 at the unit level: 200 start/stop cycles, measured in a process of their own (Task 057J, L-380) ----

    /// Given ONLY to the child process of the test below: the evidence folder of the run, whose unique name identifies the run.
    const ISOLATED: &str = "MF_FSWATCH_ISOLATED_RUN";
    const CYCLES: u32 = 200;
    const GROWTH_LIMIT: u32 = 100;
    const STOP_LIMIT: Duration = Duration::from_secs(2);
    const CHILD_LIMIT: Duration = Duration::from_secs(120);

    /// The arguments of the child: exactly this one test, nothing beside it.
    fn child_args() -> [&'static str; 3] {
        const FULL: &str = concat!(
            module_path!(),
            "::stopping_with_a_pending_call_is_prompt_and_leaks_nothing"
        );
        let name = FULL.split_once("::").expect("crate name").1;
        ["--exact", name, "--test-threads=1"]
    }

    #[derive(Debug, Clone, PartialEq)]
    struct Measured {
        before: u32,
        after: u32,
        cycles: u32,
        slowest_stop: Duration,
    }

    impl Measured {
        fn check(&self) -> Result<(), String> {
            let Self {
                before,
                after,
                cycles,
                slowest_stop,
            } = self;
            if *cycles != CYCLES || *before == 0 || *after == 0 {
                Err(format!("incomplete measurement: {self:?}"))
            } else if *slowest_stop >= STOP_LIMIT {
                Err(format!("stop must not hang: {slowest_stop:?}"))
            } else if *after >= before + GROWTH_LIMIT {
                Err(format!(
                    "handles grew from {before} to {after} over {cycles} start/stop cycles"
                ))
            } else {
                Ok(())
            }
        }

        fn report(&self, run: &str, pid: u32) -> String {
            format!(
                "run={run} pid={pid} before={} after={} cycles={} slowest_stop_us={} end\n",
                self.before,
                self.after,
                self.cycles,
                self.slowest_stop.as_micros()
            )
        }

        /// Accepts only the complete report of exactly this run and process.
        fn parse(text: &str, run: &str, pid: u32) -> Result<Self, String> {
            let field = |key: &str| {
                text.split_whitespace()
                    .find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
                    .and_then(|v| v.parse::<u32>().ok())
            };
            (|| {
                let m = Self {
                    before: field("before")?,
                    after: field("after")?,
                    cycles: field("cycles")?,
                    slowest_stop: Duration::from_micros(field("slowest_stop_us")?.into()),
                };
                (m.report(run, pid) == text).then_some(m)
            })()
            .ok_or_else(|| format!("not the report of run {run}, process {pid}: {text:?}"))
        }
    }

    /// The scenario itself. Nothing but the cycles happens between the two readings.
    fn measure(dir: &Path) -> Measured {
        let before = process_handle_count().expect("handle count before the cycles");
        let (mut cycles, mut slowest_stop) = (0, Duration::ZERO);
        for _ in 0..CYCLES {
            let (tx, _rx) = sync_channel(16);
            let mut w = FolderWatch::start(dir, true, 9, tx, false).unwrap();
            let t0 = std::time::Instant::now();
            w.stop();
            let took = t0.elapsed();
            assert!(took < STOP_LIMIT, "stop must not hang: {took:?}");
            slowest_stop = slowest_stop.max(took);
            cycles += 1;
        }
        let after = process_handle_count().expect("handle count after the cycles");
        Measured {
            before,
            after,
            cycles,
            slowest_stop,
        }
    }

    /// The child process: measures, leaves its report outside the watched folder and applies the limits itself.
    fn isolated_run(run: &Path) {
        use std::io::Write;
        let args: Vec<String> = std::env::args().skip(1).collect();
        assert_eq!(args, child_args(), "{ISOLATED} is for the child only");
        let dir = scratch("stop");
        let m = measure(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        let name = run.file_name().unwrap().to_string_lossy();
        std::fs::File::create_new(run.join("report.txt"))
            .unwrap()
            .write_all(m.report(&name, std::process::id()).as_bytes())
            .unwrap();
        m.check().unwrap_or_else(|e| panic!("{e}"));
    }

    /// How the child ended (`Err`: a failure exit or the time limit), its id and its bounded output.
    struct ChildRun {
        end: Result<(), String>,
        pid: u32,
        stdout: String,
        stderr: String,
    }

    /// Runs this test binary once more, in a job that ends the child and everything it started; time and output are bounded.
    fn run_child(run: &Path, args: &[&str], limit: Duration) -> Result<ChildRun, String> {
        use std::io::Read;
        use std::process::{Command, Stdio};
        fn text(r: impl Read + Send + 'static) -> JoinHandle<String> {
            std::thread::spawn(move || {
                let mut v = Vec::new();
                let _ = r.take(64 * 1024).read_to_end(&mut v);
                String::from_utf8_lossy(&v).into_owned()
            })
        }
        let job = proc_job::Job::new_kill_on_close().map_err(|e| format!("job: error {e}"))?;
        let mut cmd = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        cmd.args(args)
            .env(ISOLATED, run)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = proc_job::spawn_in_job(&job, &mut cmd)?;
        let pid = child.id();
        let stdout = text(child.stdout.take().ok_or("no stdout")?);
        let stderr = text(child.stderr.take().ok_or("no stderr")?);
        let t0 = std::time::Instant::now();
        let end = loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(s) if s.success() => break Ok(()),
                Some(s) => break Err(format!("it failed: {s}")),
                None if t0.elapsed() >= limit => break Err(format!("no end within {limit:?}")),
                None => std::thread::sleep(Duration::from_millis(10)),
            }
        };
        job.terminate(1);
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(scratch_path("stop", pid));
        Ok(ChildRun {
            end,
            pid,
            stdout: stdout.join().unwrap_or_default(),
            stderr: stderr.join().unwrap_or_default(),
        })
    }

    /// The only way to a PASS: the child succeeded, ran exactly one test, and left the complete report of this run within the limits.
    fn judge(c: &ChildRun, report: Result<String, String>, run: &str) -> Result<Measured, String> {
        let m = report.and_then(|t| Measured::parse(&t, run, c.pid));
        c.end.clone().map_err(|e| format!("{e}; {m:?}"))?;
        let results: Vec<&str> = c
            .stdout
            .lines()
            .filter(|l| l.starts_with("test result:"))
            .collect();
        if !matches!(results[..], [r] if r.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"))
        {
            return Err(format!("not exactly one executed test: {results:?}"));
        }
        if c.pid == std::process::id() {
            return Err("measured in the process of the other tests".into());
        }
        let m = m?;
        m.check()?;
        Ok(m)
    }

    /// WATCH-R05 at the unit level: stopping while a call is pending (no change ever arrives) is quick, repeated start/stop leaves no handle
    /// behind, and a stop right after start (the call was just issued) is safe. The handle count is PROCESS-wide, so among the parallel tests of
    /// the binary it also counts THEIR handles (it grew by 58 in Task 017-V and by 466 in Task 057I; those handles were not traced). Hence the
    /// whole scenario runs in one child process that runs nothing else. A leak costs 3 handles per cycle (directory, io event, stop event); a
    /// single one per cycle would be 200 over the 200 cycles, the limit is 100. The report of every run stays in the evidence folder.
    #[test]
    fn stopping_with_a_pending_call_is_prompt_and_leaks_nothing() {
        if let Some(run) = std::env::var_os(ISOLATED) {
            return isolated_run(Path::new(&run));
        }
        let run = crate::test_evidence::fresh_dir("fswatch-stop");
        let name = run.file_name().unwrap().to_string_lossy().into_owned();
        let c = run_child(&run, &child_args(), CHILD_LIMIT).expect("the child process");
        let report = std::fs::read_to_string(run.join("report.txt")).map_err(|e| e.to_string());
        match judge(&c, report, &name) {
            Ok(m) => println!(
                "isolated process {} (parent {}): {m:?}",
                c.pid,
                std::process::id()
            ),
            Err(e) => {
                // every line is marked, so that the failure digest of the gate does not read a second list of tests
                let told: String = (c.stdout.lines().chain(c.stderr.lines()))
                    .map(|l| format!("\n  child| {l}"))
                    .collect();
                panic!("isolated process {}: {e}{told}", c.pid);
            }
        }
    }

    /// The limits and the confirmation can fail: the first growth that is too much, a failed reading, and every way in which the child did not
    /// measure although nothing complained.
    #[test]
    fn the_isolated_measurement_cannot_pass_by_accident() {
        let m = |after, cycles, ms| Measured {
            before: 50,
            after,
            cycles,
            slowest_stop: Duration::from_millis(ms),
        };
        let good = m(149, CYCLES, 1999);
        assert_eq!(good.check(), Ok(()), "+99");
        assert!(m(150, CYCLES, 1).check().unwrap_err().contains("grew"));
        assert!(m(50, CYCLES, 2000).check().unwrap_err().contains("hang"));
        assert!(m(50, CYCLES - 1, 1).check().is_err());
        assert!(m(0, CYCLES, 1).check().is_err());
        let e = handle_count_of(HANDLE::default()).expect_err("no process");
        assert!(e.to_string().contains("GetProcessHandleCount"), "{e}");

        let one = "running 1 test\ntest x ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out\n";
        let none = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 10 filtered out\n";
        let pid = std::process::id() + 1;
        let try_ = |end: Result<(), String>, pid, stdout: &str, report: Result<String, String>| {
            let c = ChildRun {
                end,
                pid,
                stdout: stdout.into(),
                stderr: String::new(),
            };
            judge(&c, report, "run-7")
        };
        let text = good.report("run-7", pid);
        assert_eq!(try_(Ok(()), pid, one, Ok(text.clone())), Ok(good.clone()));
        let own = std::process::id();
        for (what, r) in [
            ("no test ran", try_(Ok(()), pid, none, Ok(text.clone()))),
            (
                "two results",
                try_(Ok(()), pid, &one.repeat(2), Ok(text.clone())),
            ),
            ("no report", try_(Ok(()), pid, one, Err("not found".into()))),
            (
                "cut report",
                try_(Ok(()), pid, one, Ok(text.replace(" end\n", ""))),
            ),
            (
                "other run",
                try_(Ok(()), pid, one, Ok(good.report("run-6", pid))),
            ),
            (
                "other process",
                try_(Ok(()), pid, one, Ok(good.report("run-7", pid + 1))),
            ),
            (
                "own process",
                try_(Ok(()), own, one, Ok(good.report("run-7", own))),
            ),
            ("failed", try_(Err("exit 101".into()), pid, one, Ok(text))),
            (
                "too many",
                try_(Ok(()), pid, one, Ok(m(150, CYCLES, 1).report("run-7", pid))),
            ),
        ] {
            assert!(r.is_err(), "{what}: {r:?}");
        }
    }

    #[test]
    fn real_directory_reports_create_rename_delete_and_stops_cleanly() {
        let dir = std::env::temp_dir().join(format!("mf-fswatch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = sync_channel(4096);
        let mut w = FolderWatch::start(&dir, true, 7, tx, false).unwrap();
        // No sleeps: the watch is armed when `start` returned, and changes between two of the thread's calls are kept by the operating system.
        std::fs::write(dir.join("a.mp4"), b"x").unwrap();
        std::fs::rename(dir.join("a.mp4"), dir.join("b.mp4")).unwrap();
        std::fs::remove_file(dir.join("b.mp4")).unwrap();
        let mut seen = Vec::new();
        while let Ok((t, ev)) = rx.recv_timeout(Duration::from_millis(1500)) {
            assert_eq!(t, 7);
            seen.push(ev);
        }
        assert!(
            seen.contains(&RawEvent::Touched(dir.join("a.mp4"))),
            "{seen:?}"
        );
        assert!(
            seen.contains(&RawEvent::Gone(dir.join("a.mp4"))),
            "{seen:?}"
        );
        assert!(
            seen.contains(&RawEvent::Touched(dir.join("b.mp4"))),
            "{seen:?}"
        );
        assert!(
            seen.contains(&RawEvent::Gone(dir.join("b.mp4"))),
            "{seen:?}"
        );
        let t0 = std::time::Instant::now();
        w.stop();
        assert!(t0.elapsed() < Duration::from_secs(2), "stop must not hang");
        w.stop(); // idempotent
        let _ = std::fs::remove_dir_all(&dir);
    }
}
