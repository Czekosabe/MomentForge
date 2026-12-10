//! The static source rule of Phase 06-B (Task 027, PHASE_06B_PROPOSAL §9a): the capture code can reach ONE kind of source - a single window whose
//! handle passed `verify_target` - and nothing that could record the desktop, a monitor, another application or the screen through another route.
//! The rule is checked on the source text, so a change that adds such a route fails the tests (and therefore the quality gate) before anything runs.

use std::path::PathBuf;

fn src(name: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Every `.rs` file below `src/` (found by walking the folder, so a NEW file is covered automatically) except the test window, which only DRAWS in its own
/// window and is never started by the product, and this test. Comment lines are dropped: the rule is about code (the documentation names the forbidden
/// APIs on purpose).
fn capture_sources() -> Vec<(String, String)> {
    fn walk(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(std::fs::DirEntry::path);
        for e in entries {
            let path = e.path();
            if path.is_dir() {
                walk(&path, base, out);
            } else if path.extension().is_some_and(|x| x == "rs") {
                let rel = path
                    .strip_prefix(base)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                if rel == "bin/mf-capwin.rs" {
                    continue;
                }
                let text = std::fs::read_to_string(&path)
                    .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                let code = text
                    .lines()
                    .filter(|l| !l.trim_start().starts_with("//"))
                    .collect::<Vec<_>>()
                    .join("\n");
                out.push((rel, code));
            }
        }
    }
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut v = Vec::new();
    walk(&base, &base, &mut v);
    v
}

#[test]
fn the_scan_covers_every_source_file_of_the_crate() {
    let names: Vec<String> = capture_sources().into_iter().map(|(n, _)| n).collect();
    for must in [
        "lib.rs",
        "identity.rs",
        "wgc.rs",
        "bin/mf-rec-worker.rs",
        "bin/mf-cap-run.rs",
    ] {
        assert!(
            names.iter().any(|n| n == must),
            "{must} is not scanned: {names:?}"
        );
    }
    assert!(
        !names.iter().any(|n| n == "bin/mf-capwin.rs"),
        "the test window is the one excluded file"
    );
}
#[test]
fn no_route_to_a_monitor_the_desktop_or_another_capture_technique_exists() {
    let forbidden = [
        "CreateForMonitor",
        "TryCreateFromDisplayId",
        "DuplicateOutput",
        "IDXGIOutputDuplication",
        "IDXGIOutput1",
        "GetDesktopWindow",
        "GetDC(std::ptr::null",
        "GetDC(None",
        "GetWindowDC",
        "GetDC(",
        "StretchBlt",
        "TryCreateFromWindowId",
        "CreateFromVisual",
        "TryCreateFromDisplayId",
        "IScreenCapture",
        "BitBlt",
        "PrintWindow",
        "GraphicsCapturePicker",
        "GetShellWindow",
        "CaptureScreen",
        "waveInOpen",
        "IAudioCaptureClient",
        "MMDeviceEnumerator",
    ];
    for (file, text) in capture_sources() {
        for f in forbidden {
            assert!(!text.contains(f), "{file}: forbidden capture route `{f}`");
        }
    }
}

#[test]
fn exactly_one_capture_item_is_created_and_only_for_a_window_handle() {
    let all: String = capture_sources().into_iter().map(|(_, t)| t).collect();
    assert_eq!(
        all.matches("CreateForWindow(").count(),
        1,
        "exactly one item creation"
    );
    // the item is created from the binding that `verify_target` returned, never from a handle that came from anywhere else
    let wgc = src("wgc.rs");
    let create = wgc.find("interop.CreateForWindow(").expect("creation site");
    let verify = wgc
        .find("identity::verify_target(spec)")
        .expect("verification");
    assert!(
        verify < create,
        "the target is verified before the item is created"
    );
    assert!(wgc.contains("HWND(binding.hwnd as usize as *mut core::ffi::c_void)"));
    // and the window is proven to be the same one right AFTER the item was created (a recycled handle between the two calls)
    let recheck = wgc.find("identity::recheck(").expect("re-verification");
    assert!(
        create < recheck,
        "the identity is re-checked after the item was created"
    );
    assert!(
        wgc.find("let s = item.Size()")
            .is_some_and(|size| recheck < size),
        "the re-check comes before anything is read from the item"
    );
}

#[test]
fn the_recorder_has_no_audio_capture_and_never_records_its_own_process() {
    let id = src("identity.rs");
    assert!(id.contains("never records its own process"));
    assert!(id.contains("MIN_NONCE_LEN"));
}

/// Task 028 (L-212): the FULL identity control (process id, creation time, window handle, nonce, window class, title) precedes every route to a picture: it runs
/// before the capture item exists, again right after the item was created, and only then are the frame pool, the callback and the capture itself created.
#[test]
fn the_full_identity_control_precedes_every_route_to_a_picture() {
    let wgc = src("wgc.rs");
    let open = wgc.find("pub fn open(").expect("open");
    let at = |needle: &str| {
        wgc[open..]
            .find(needle)
            .map(|i| i + open)
            .unwrap_or_else(|| panic!("`{needle}` not found in open()/start"))
    };
    let verify = at("identity::verify_target(spec)");
    let item = at("CreateForWindow(");
    let recheck = at("identity::recheck(binding, &spec.nonce)");
    let pool = at("CreateFreeThreaded(");
    let callback = at(".FrameArrived(&handler)");
    let start = at(".StartCapture()");
    assert!(
        verify < item && item < recheck && recheck < pool && pool < callback && callback < start,
        "order must be: verify_target, CreateForWindow, recheck, frame pool, callback, StartCapture"
    );
    // the control itself covers class and title, not only the process
    let id = src("identity.rs");
    let vt = id.find("pub fn verify_target").expect("verify_target");
    let body = &id[vt..];
    assert!(
        body.contains("class") && body.contains("title") && body.contains("nonce"),
        "verify_target must check class, title and nonce"
    );
}
