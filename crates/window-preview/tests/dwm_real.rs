//! The preview against the REAL DWM, with windows created by this test only (own controlled windows; nothing of the user is touched, nothing is captured or
//! read: DWM returns no pixels). One sequential scenario, because the live-registration counter is process-wide.
//!
//! What this cannot judge: whether the thumbnail LOOKS right (that needs reading the screen = capturing the desktop, which is not authorised); that part of the
//! acceptance stays NOT RUN (docs/phases/WINDOW_PREVIEW_TASK044.md).
#![cfg(windows)]
#![allow(unsafe_code)] // the test creates and destroys its own windows through windows-sys; each block says why it is sound

use window_preview::controller::{
    BackendError, PreviewController, PreviewTarget, ThumbnailBackend,
};
use window_preview::facts_token;
use window_preview::model::{PanelRect, PreviewState, Reason};
use window_preview::sys::{DwmBackend, live_thumbnails};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::System::Threading::{
    GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetClassNameW, GetClientRect, SW_MINIMIZE, SW_RESTORE,
    SW_SHOWNOACTIVATE, SetWindowDisplayAffinity, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
};

/// The live-registration counter is process-wide, so the tests of this file run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Creates one of OUR test windows (class STATIC, never painted, not activated).
fn make_window(title: &str, x: i32, w: i32, h: i32) -> HWND {
    let class = wide("STATIC");
    let name = wide(title);
    // SAFETY: both strings are NUL-terminated and outlive the call; the class is a system class; no parent, menu or creation data.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            name.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            x,
            60,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    assert!(!hwnd.is_null(), "CreateWindowExW failed");
    // SAFETY: `hwnd` is the window just created by this thread.
    unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    hwnd
}

fn client(hwnd: HWND) -> (i32, i32) {
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `r` is a live local; `hwnd` is one of our windows.
    assert!(unsafe { GetClientRect(hwnd, &raw mut r) } != 0);
    (r.right - r.left, r.bottom - r.top)
}

fn resources() -> (u32, u32, u32) {
    let mut handles = 0u32;
    // SAFETY: the pseudo handle of the current process is always valid; `handles` is a live local.
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &raw mut handles) };
    // SAFETY: read-only counters of the current process.
    let (gdi, user) = unsafe {
        (
            GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS),
            GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS),
        )
    };
    (handles, gdi, user)
}

fn id(h: HWND) -> u64 {
    h as usize as u64
}

/// The identity facts of one of OUR windows: its real class (read from the system) and a fixed image token (the test process is its own image).
fn test_facts(hwnd: u64, _pid: u32, _start: Option<u64>) -> Option<u64> {
    let mut buf = [0u16; 128];
    // SAFETY: `buf` is a live buffer of the stated length; a handle that names no window returns 0.
    let n = unsafe { GetClassNameW(hwnd as usize as HWND, buf.as_mut_ptr(), 128) };
    (n > 0).then(|| facts_token(&String::from_utf16_lossy(&buf[..n as usize]), "test-image"))
}

fn backend() -> DwmBackend {
    DwmBackend::with_facts_provider(test_facts)
}

/// A preview target of one of our windows (the owner process is this process; the creation time and the class/image token are the real ones).
fn tgt(h: HWND) -> Option<PreviewTarget> {
    let pid = std::process::id();
    Some(PreviewTarget {
        hwnd: id(h),
        pid,
        created: proc_job::ProcessIdentity::of(pid)
            .expect("own process identity")
            .start,
        facts: test_facts(id(h), pid, None).expect("own window class"),
    })
}

fn panel() -> PanelRect {
    PanelRect {
        left: 8,
        top: 8,
        right: 328,
        bottom: 188,
    }
}

#[test]
fn the_real_dwm_follows_the_rules_with_own_windows() {
    let _one_at_a_time = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dest = make_window("MF-PREVIEW-TEST-DEST", 40, 700, 500);
    let a = make_window("MF-PREVIEW-TEST-A", 80, 500, 300);
    let b = make_window("MF-PREVIEW-TEST-B", 120, 420, 420);
    assert_eq!(live_thumbnails(), 0);

    // 1. register, the size is the CLIENT area, show, release
    let mut be = backend();
    let h = be.register(id(dest), id(a)).expect("register");
    assert_eq!(live_thumbnails(), 1);
    let size = be.source_size(&h).expect("size");
    assert_eq!(
        size,
        client(a),
        "DWM reports the client area (client-only flag set at registration)"
    );
    be.update(&h, panel()).expect("update");
    be.unregister(h);
    assert_eq!(live_thumbnails(), 0);

    // 2. the controller on the real backend: aspect kept, one registration, release on close
    let mut c = PreviewController::new(backend(), id(dest));
    c.select(tgt(a));
    match c.frame(panel()) {
        PreviewState::Showing { shown } => {
            let (cw, ch) = client(a);
            let lhs = i64::from(shown.width()) * i64::from(ch);
            let rhs = i64::from(shown.height()) * i64::from(cw);
            assert!(
                (lhs - rhs).abs() <= i64::from(cw.max(ch)),
                "aspect ratio kept: {shown:?} for {cw}x{ch}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert_eq!((c.active_count(), live_thumbnails()), (1, 1));
    c.select(tgt(b));
    assert_eq!(
        live_thumbnails(),
        0,
        "the old thumbnail is released at the selection change"
    );
    assert!(matches!(c.frame(panel()), PreviewState::Showing { .. }));
    assert_eq!(live_thumbnails(), 1);
    c.close_panel();
    assert_eq!(live_thumbnails(), 0);

    // 3. a minimized source is unavailable and released; restoring brings it back
    assert!(matches!(c.frame(panel()), PreviewState::Showing { .. }));
    // SAFETY: our own window.
    unsafe { ShowWindow(b, SW_MINIMIZE) };
    assert_eq!(
        c.frame(panel()),
        PreviewState::Unavailable(Reason::Minimized)
    );
    assert_eq!(live_thumbnails(), 0);
    // SAFETY: our own window.
    unsafe { ShowWindow(b, SW_RESTORE) };
    assert!(matches!(c.frame(panel()), PreviewState::Showing { .. }));

    // 4. a capture-protected own window is never registered (and nothing is done to get around it)
    // SAFETY: our own window; the affinity is set back below.
    let set = unsafe { SetWindowDisplayAffinity(a, WDA_EXCLUDEFROMCAPTURE) } != 0;
    if set {
        c.select(tgt(a));
        assert_eq!(
            c.frame(panel()),
            PreviewState::Unavailable(Reason::Protected)
        );
        assert_eq!(live_thumbnails(), 0);
        // SAFETY: our own window.
        unsafe { SetWindowDisplayAffinity(a, WDA_NONE) };
    } else {
        eprintln!("NOT RUN: SetWindowDisplayAffinity is not available on this system");
    }

    // 5. a stale handle is refused by DWM without a crash, and a destroyed source is reported as closed
    let mut be = backend();
    assert!(
        be.register(id(dest), 0xDEAD_BEEF).is_err(),
        "a handle that names no window cannot be registered"
    );
    assert_eq!(live_thumbnails(), 0);
    let victim = make_window("MF-PREVIEW-TEST-VICTIM", 160, 300, 200);
    c.select(tgt(victim));
    assert!(matches!(c.frame(panel()), PreviewState::Showing { .. }));
    // SAFETY: our own window, destroyed by the thread that created it.
    unsafe { DestroyWindow(victim) };
    assert_eq!(
        c.frame(panel()),
        PreviewState::Unavailable(Reason::SourceClosed)
    );
    assert_eq!(live_thumbnails(), 0);
    // the raw error code of a query on a vanished source is what the controller maps to "closed"
    let h = be.register(id(dest), id(b)).expect("register");
    // SAFETY: the source of the registration is destroyed on purpose below; `b2` is our own window.
    let b2 = make_window("MF-PREVIEW-TEST-B2", 200, 300, 200);
    let h2 = be.register(id(dest), id(b2)).expect("register");
    // SAFETY: our own window.
    unsafe { DestroyWindow(b2) };
    assert_eq!(be.source_size(&h2), Err(BackendError::SourceGone));
    be.unregister(h2);
    be.unregister(h);
    assert_eq!(live_thumbnails(), 0);

    // 6. repeated selection changes: 200 cycles of open / change / close do not leak registrations, handles, GDI or USER objects
    let mut c = PreviewController::new(backend(), id(dest));
    for _ in 0..3 {
        c.select(tgt(a));
        c.frame(panel());
        c.close_panel();
    }
    let before = resources();
    let mut peak = 0usize;
    for i in 0..200u32 {
        c.select(tgt(if i % 2 == 0 { a } else { b }));
        c.frame(panel());
        peak = peak.max(live_thumbnails());
        if i % 7 == 0 {
            c.close_panel();
        }
    }
    c.select(None);
    drop(c);
    let after = resources();
    assert_eq!(peak, 1, "never more than one thumbnail at a time");
    assert_eq!(live_thumbnails(), 0);
    assert!(
        after.0 <= before.0 + 2,
        "process handles {before:?} -> {after:?}"
    );
    assert!(
        after.1 <= before.1 + 2 && after.2 <= before.2 + 2,
        "GDI/USER objects {before:?} -> {after:?}"
    );

    // SAFETY: our own windows, destroyed by the thread that created them.
    unsafe {
        DestroyWindow(a);
        DestroyWindow(b);
        DestroyWindow(dest);
    }
}

/// Identity against the real system: the same handle with another creation time / class token is refused; nothing is registered for it.
#[test]
fn a_wrong_identity_is_refused_by_the_real_system_and_registers_nothing() {
    let _one_at_a_time = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dest = make_window("mf-preview-id-dest", 40, 400, 240);
    let src = make_window("mf-preview-id-src", 460, 320, 200);
    let before = live_thumbnails();
    for bad in [
        // a recycled process id: same pid and handle, another creation time
        PreviewTarget {
            created: tgt(src).unwrap().created + 1,
            ..tgt(src).unwrap()
        },
        // the handle belongs to another process than the chosen one
        PreviewTarget {
            pid: std::process::id() + 1,
            ..tgt(src).unwrap()
        },
        // another class/image under the same handle
        PreviewTarget {
            facts: tgt(src).unwrap().facts ^ 1,
            ..tgt(src).unwrap()
        },
        // an incomplete choice
        PreviewTarget {
            created: 0,
            ..tgt(src).unwrap()
        },
    ] {
        let mut c = PreviewController::new(backend(), id(dest));
        c.select(Some(bad));
        let s = c.frame(panel());
        assert!(
            matches!(s, PreviewState::Unavailable(_)),
            "a wrong identity must not show: {bad:?} -> {s:?}"
        );
        assert_eq!(live_thumbnails(), before, "nothing registered for {bad:?}");
    }
    // the right identity is shown
    let mut c = PreviewController::new(backend(), id(dest));
    c.select(tgt(src));
    assert!(matches!(c.frame(panel()), PreviewState::Showing { .. }));
    drop(c);
    assert_eq!(live_thumbnails(), before);
    // a backend without a facts provider can never confirm the class and image: no preview
    let mut c = PreviewController::new(DwmBackend::new(), id(dest));
    c.select(tgt(src));
    assert_eq!(
        c.frame(panel()),
        PreviewState::Unavailable(Reason::Unconfirmed)
    );
    drop(c);
    // SAFETY: both windows were created by this thread and are destroyed once.
    unsafe {
        DestroyWindow(src);
        DestroyWindow(dest);
    }
}
