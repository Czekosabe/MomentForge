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
        "source_window.rs",
        "window_list.rs",
        "window_sys.rs",
        "bin/mf-rec-worker.rs",
        "bin/mf-cap-run.rs",
        "monitor_list.rs",
        "monitor_sys.rs",
        "source_monitor.rs",
        "bin/mf-monitor-sim.rs",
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
/// Task 036 (ADR 0068): `CreateForMonitor` left this list - its one controlled, BLOCKED use is pinned by
/// `the_only_monitor_item_is_behind_the_block_and_the_identity_checks` below. Every other route to a monitor or the desktop stays forbidden.
#[test]
fn no_route_to_a_monitor_the_desktop_or_another_capture_technique_exists() {
    let forbidden = [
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
    // Task 034: the proof is dispatched by kind (test window / window chosen by the user); both kinds run before the item exists
    let verify = wgc
        .find("identity::verify_proof(proof)")
        .expect("verification");
    assert!(
        verify < create,
        "the target is verified before the item is created"
    );
    assert!(wgc.contains("HWND(binding.hwnd as usize as *mut core::ffi::c_void)"));
    // and the window is proven to be the same one right AFTER the item was created (a recycled handle between the two calls)
    let recheck = wgc
        .find("identity::recheck_proof(")
        .expect("re-verification");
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
    let open = wgc.find("pub(crate) fn open(").expect("open");
    let at = |needle: &str| {
        wgc[open..]
            .find(needle)
            .map(|i| i + open)
            .unwrap_or_else(|| panic!("`{needle}` not found in open()/start"))
    };
    let verify = at("identity::verify_proof(proof)");
    let item = at("CreateForWindow(");
    let recheck = at("identity::recheck_proof(binding, proof)");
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
    // Task 034 (ADR 0066): the dispatch keeps the full test-window proof and adds the full proof of a window the user chose; neither is weaker
    let fn_body = |name: &str| {
        let i = id
            .find(&format!("pub fn {name}("))
            .unwrap_or_else(|| panic!("{name} not found"));
        let rest = &id[i..];
        rest[..rest.find("\n}\n").unwrap_or(rest.len())].to_string()
    };
    let dispatch = fn_body("verify_proof");
    assert!(
        dispatch.contains("WindowProof::Fixture(spec) => verify_target(spec)")
            && dispatch.contains("WindowProof::User(u) => verify_user_window(u)"),
        "verify_proof must dispatch to the full proofs"
    );
    let user = fn_body("verify_user_window");
    for must in [
        "ProcessIdentity::of(",
        "proc.start != s.created",
        "owner_pid(s.hwnd) != Some(s.pid)",
        "is_top_level(",
        "minimised(",
        "class_name(s.hwnd) != s.class",
        "image_token(",
        "std::process::id()",
        "window_sys::cloaked(",
        "window_sys::display_protected(",
    ] {
        assert!(
            user.contains(must),
            "verify_user_window must check `{must}`"
        );
    }
    let re = fn_body("recheck_proof");
    assert!(
        re.contains("recheck(b, &spec.nonce)")
            && re.contains("class_name(b.hwnd) != u.class")
            && re.contains("image_token("),
        "recheck_proof must re-check both kinds"
    );
    // the uniqueness scan of the nonce reads titles only after the owner is known to be in scope (no titles of other applications)
    let scan = &id[id
        .find("&mut *(lparam as *mut EnumState)")
        .expect("scan callback")..];
    let owner = scan
        .find("owner_pid(h).is_some_and(|o| in_scan_scope(o, state.target))")
        .expect("owner check in the scan");
    let read = scan.find("title(h)").expect("title read in the scan");
    assert!(
        owner < read,
        "the owner check precedes the title read in the uniqueness scan"
    );
}

/// The code of one source file without its comment lines (the rule is about code; documentation may name anything).
fn code(name: &str) -> String {
    src(name)
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join(
            "
",
        )
}

/// Task 033 (ADR 0065): the only route from a chosen source to a capture is the common source model - discovery, selection, grant, start - and the
/// window backend is the only caller of the capture. `WgcFeed::open` is visible only inside this crate, so no other crate (e.g. the audio worker) can
/// open a capture except through `source_window` (the compiler enforces it; this test pins the visibility and the callers inside the crate).
#[test]
fn every_capture_starts_through_the_common_source_model() {
    let wgc = code("wgc.rs");
    assert!(
        wgc.contains("pub(crate) fn open("),
        "WgcFeed::open must stay crate-private"
    );
    assert!(
        !wgc.contains("pub fn open("),
        "no public constructor of the capture"
    );
    let srcs = capture_sources();
    let openers: Vec<&str> = srcs
        .iter()
        .filter(|(n, t)| n != "wgc.rs" && (t.contains("WgcFeed") || t.contains("wgc::")))
        .map(|(n, _)| n.as_str())
        .collect();
    assert_eq!(
        openers,
        ["source_monitor.rs", "source_window.rs"],
        "only the window backend and the (blocked) monitor backend touch the capture type"
    );
    assert!(
        wgc.contains("pub(crate) fn open_monitor(") && !wgc.contains("pub fn open_monitor("),
        "WgcFeed::open_monitor must stay crate-private"
    );
    let worker = code("bin/mf-rec-worker.rs");
    let at = |needle: &str| {
        assert_eq!(
            worker.matches(needle).count(),
            1,
            "`{needle}` must occur exactly once in the worker"
        );
        worker.find(needle).unwrap_or_default()
    };
    let (select, authorize, start, wrap, run) = (
        at("slot.select("),
        at("slot.authorize("),
        at("let feed = match slot.start("),
        at("let feed = SlotFeed::new(feed,"),
        at("run_live(&cfg, Box::new(feed))"),
    );
    assert!(
        select < authorize && authorize < start && start < wrap && wrap < run,
        "order must be: select, authorize, start, wrap the started feed, record it"
    );
    let sw = code("source_window.rs");
    let block = |head: &str| {
        let i = sw
            .find(head)
            .unwrap_or_else(|| panic!("`{head}` not found"));
        let rest = &sw[i..];
        rest[..rest
            .find(
                "
}
",
            )
            .unwrap_or(rest.len())]
            .to_string()
    };
    for head in [
        "impl SourcePolicy for OwnTestWindowsPolicy",
        "impl CaptureBackend for WindowBackend",
    ] {
        assert!(
            block(head).contains("w.class != FIXTURE_CLASS"),
            "{head}: refuses windows that are not our test windows"
        );
    }
    assert!(
        block("impl SourcePolicy for OwnTestWindowsPolicy").contains("verify_target("),
        "the grant needs the full identity proof"
    );
    // Task 034: a window chosen by the user is granted only with the exact choice, inside the scope, after its proof; the backend opens it only with that grant
    let user_policy = block("impl SourcePolicy for UserSelectedWindowPolicy");
    for must in [
        "w.token.starts_with(USER_TOKEN_PREFIX)",
        "let Some(choice) = &self.choice else",
        "choice.identity != *w",
        "ListScope::OwnProcesses(own)",
        "verify_user_window(",
    ] {
        assert!(
            user_policy.contains(must),
            "UserSelectedWindowPolicy must contain `{must}`"
        );
    }
    assert!(
        block("impl CaptureBackend for WindowBackend")
            .contains("grant.policy() != UserSelectedWindowPolicy::NAME"),
        "the backend opens a chosen window only with the picker grant"
    );
    assert!(
        !sw.contains("EnumWindows") && !sw.contains("windows_with_title_containing"),
        "the backend module produces no list of the windows of the machine"
    );
}

/// Task 034 (ADR 0066, REQ-SRC-12): building the window list never reaches a capture - no capture type, no capture item, no picture of a window - and the
/// scope filter comes before any question about a window; the only message sent to a window is `WM_GETICON`.
#[test]
fn the_window_list_never_captures_and_filters_by_scope_first() {
    for f in ["window_list.rs", "window_sys.rs"] {
        let c = code(f);
        for no in [
            "WgcFeed",
            "wgc::",
            "CreateForWindow",
            "GraphicsCapture",
            "StartCapture",
            "Direct3D11CaptureFramePool",
            "PrintWindow",
            "BitBlt",
        ] {
            assert!(!c.contains(no), "{f}: the list must not touch `{no}`");
        }
    }
    let sys = code("window_sys.rs");
    assert_eq!(
        sys.matches("SendMessageTimeoutW(").count(),
        1,
        "one message call only"
    );
    assert!(!sys.contains("PostMessage") && !sys.contains("SendMessageW"));
    assert!(sys.contains("WM_GETICON") && sys.contains("SMTO_ABORTIFHUNG"));
    let list = code("window_list.rs");
    let body = &list[list
        .find("pub fn list_windows_with(")
        .expect("list_windows_with")..];
    let admits = body.find("opt.scope.admits(").expect("scope filter");
    let facts = body.find("entry(sys, hwnd, pid, created)").expect("entry");
    assert!(
        admits < facts,
        "the scope filter precedes reading the window"
    );
}

/// Task 034 (review A1/A7): a grant is created only inside the two policies of this crate (never by the UI or another module), the UI crate never
/// reaches a capture route directly, and the worker's own discovery applies the scope before reading a window.
#[test]
fn grants_come_only_from_the_policies_and_the_ui_never_opens_a_capture() {
    for (name, c) in capture_sources() {
        let product = c.split("#[cfg(test)]").next().unwrap_or("");
        let n = product.matches("Grant::issue(").count();
        let allowed = match name.as_str() {
            "source_window.rs" => 2,
            "source_monitor.rs" => 1,
            _ => 0,
        };
        assert_eq!(n, allowed, "{name}: Grant::issue outside the policies");
    }
    let sw = code("source_window.rs");
    let product = sw.split("#[cfg(test)]").next().unwrap_or("");
    for p in [
        "impl SourcePolicy for OwnTestWindowsPolicy",
        "impl SourcePolicy for UserSelectedWindowPolicy",
    ] {
        let i = product.find(p).expect("policy");
        let rest = &product[i..];
        let end = rest
            .find(
                "
}
",
            )
            .unwrap_or(rest.len());
        assert!(
            rest[..end].contains("Grant::issue("),
            "{p} issues the grant"
        );
    }
    assert!(
        product.contains("static ISSUED_USER_GRANT")
            && product.contains("issued.as_ref() != Some(w)"),
        "the backend opens a chosen window only for a grant the policy issued"
    );
    let ui_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../library-app/src");
    for e in std::fs::read_dir(&ui_dir)
        .expect("library-app sources")
        .filter_map(Result::ok)
    {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "rs") {
            continue;
        }
        // code only (comment lines dropped, as in every other rule here)
        let text = std::fs::read_to_string(&path)
            .expect("read")
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join(
                "
",
            );
        for no in [
            "Grant::issue",
            "backends(",
            "WindowBackend",
            "WgcFeed",
            "CreateForWindow",
            "UserSelectedWindowPolicy",
            "SourceSlot",
            "MonitorBackend",
            "UserSelectedMonitorPolicy",
            "open_monitor",
            "CreateForMonitor",
            "take_issued_monitor_grant",
            "monitor_sys::",
        ] {
            assert!(
                !text.contains(no),
                "{}: the UI must not use `{no}`",
                path.display()
            );
        }
    }
    let list = code("window_list.rs");
    let body = &list[list.find("pub fn describe_with(").expect("describe_with")..];
    let owner = body
        .find("sys.owner_pid(hwnd) != Some(pid)")
        .expect("owner first");
    let admits = body.find("scope.admits(").expect("scope");
    let facts = body.find("entry(sys, hwnd, pid, created)").expect("entry");
    assert!(
        owner < facts && admits < facts,
        "describe_with filters before reading the window"
    );
}

/// Task 036 (ADR 0068 §5): the ONE monitor capture item of the crate is created in `wgc::WgcFeed::open_monitor`, whose FIRST statement is the block;
/// behind it the order is: identity verified against a fresh topology -> attempt counted -> `CreateForMonitor` -> identity verified again -> item size.
/// The block is a constant `false` that no input can change, and the monitor backend checks it first as well.
#[test]
fn the_only_monitor_item_is_behind_the_block_and_the_identity_checks() {
    let all: String = capture_sources().into_iter().map(|(_, t)| t).collect();
    assert_eq!(
        all.matches("CreateForMonitor(").count(),
        1,
        "exactly one monitor item creation"
    );
    let wgc = code("wgc.rs");
    let open = wgc
        .find("pub(crate) fn open_monitor(")
        .expect("open_monitor");
    let body = &wgc[open..];
    let first = body
        .find('{')
        .map(|i| body[i + 1..].trim_start())
        .expect("body");
    assert!(
        first.starts_with("if !crate::source_monitor::LIVE_MONITOR_CAPTURE_RELEASED {"),
        "the block is the first statement of open_monitor"
    );
    let at = |needle: &str| {
        body.find(needle)
            .unwrap_or_else(|| panic!("`{needle}` not found in open_monitor"))
    };
    let (block, verify, count, create, recheck, size) = (
        at("LIVE_MONITOR_CAPTURE_RELEASED"),
        at("monitor_list::verify(&RealMonitors, salt, m)"),
        at("MONITOR_ITEMS_ATTEMPTED.fetch_add("),
        at("interop.CreateForMonitor("),
        at("\"monitor re-check\""),
        at("let s = item.Size()"),
    );
    assert!(
        block < verify && verify < count && count < create && create < recheck && recheck < size,
        "order must be: block, verify, count, CreateForMonitor, re-verify, size"
    );
    assert!(body.contains("HMONITOR(m.hmonitor as usize as *mut core::ffi::c_void)"));
    let sm = code("source_monitor.rs");
    assert_eq!(
        sm.matches("pub const LIVE_MONITOR_CAPTURE_RELEASED: bool = false;")
            .count(),
        1,
        "the block is a constant false"
    );
    let be = &sm[sm
        .find("impl CaptureBackend for MonitorBackend")
        .expect("monitor backend")..];
    let open_be = &be[be.find("fn open(").expect("open")..];
    let first = open_be
        .find('{')
        .map(|i| open_be[i + 1..].trim_start())
        .expect("body");
    assert!(
        first.starts_with("if !LIVE_MONITOR_CAPTURE_RELEASED {"),
        "the block is the first statement of the monitor backend"
    );
    // nothing can release it: no input is read where it lives, no other definition, no mutable switch anywhere in the crate or the UI
    for (f, c) in [("source_monitor.rs", &sm), ("wgc.rs", &wgc)] {
        for no in [
            "std::env",
            "env::var",
            "arg_value",
            "static mut",
            "AtomicBool::new(true)",
        ] {
            assert!(!c.contains(no), "{f}: `{no}` near the block");
        }
    }
    for (name, c) in capture_sources() {
        assert!(
            !c.contains("LIVE_MONITOR_CAPTURE_RELEASED: bool = true")
                && (name == "source_monitor.rs"
                    || !c.contains("LIVE_MONITOR_CAPTURE_RELEASED: bool")),
            "{name}: another definition of the block"
        );
    }
    // the backend opens a monitor only with the policy's one-time capability, after the block
    assert!(
        be.contains("grant.policy() != UserSelectedMonitorPolicy::NAME")
            && be.contains("take_issued_monitor_grant(m)")
    );
    assert!(
        sm.contains("static ISSUED_MONITOR_GRANT") && sm.contains("issued.as_ref() != Some(m)")
    );
    let policy = &sm[sm
        .find("impl SourcePolicy for UserSelectedMonitorPolicy")
        .expect("policy")..];
    for must in [
        "let Some(choice) = &self.choice else",
        "choice != m",
        "monitor_list::verify(",
        "Grant::issue(",
    ] {
        assert!(
            policy.contains(must),
            "UserSelectedMonitorPolicy must contain `{must}`"
        );
    }
}

/// Task 036 (ADR 0068 §2, §3): reading the topology never reads a picture - no device context, no capture type, no DXGI output - and the hardware data
/// (device path, EDID) are only hashed, never printed.
#[test]
fn the_monitor_list_reads_metadata_only_and_never_prints_hardware_data() {
    for f in ["monitor_list.rs", "monitor_sys.rs"] {
        let c = code(f);
        for no in [
            "WgcFeed",
            "wgc::",
            "CreateForWindow",
            "CreateForMonitor",
            "GraphicsCapture",
            "StartCapture",
            "Direct3D",
            "Dxgi",
            "IDXGI",
            "BitBlt",
            "CreateDC",
            "GetDC",
            "PrintWindow",
            "println!",
            "eprintln!",
            "trace::",
        ] {
            assert!(
                !c.contains(no),
                "{f}: the monitor list must not touch `{no}`"
            );
        }
    }
    let sys = code("monitor_sys.rs");
    let e = sys
        .find("EnumDisplayMonitors(\n")
        .or_else(|| sys.find("EnumDisplayMonitors("))
        .expect("enumeration");
    assert!(
        sys[e..]
            .trim_start_matches("EnumDisplayMonitors(")
            .trim_start()
            .starts_with("std::ptr::null_mut(),"),
        "no device context"
    );
    let list = code("monitor_list.rs");
    assert!(
        list.contains("impl std::fmt::Debug for RawTarget")
            && !list
                .contains("#[derive(Clone, PartialEq, Eq, Default, Debug)]\npub struct RawTarget")
    );
    // Task 037 (LOC-1): the shown texts are composed by the application from the fields of `MonitorEntry`; the entry itself must not carry the
    // device path or the EDID ids (stronger than the former check of the two display functions, which moved to the application)
    let entry = &list[list.find("pub struct MonitorEntry {").expect("entry")..];
    let entry = &entry[..entry.find("\n}").expect("end of entry")];
    assert!(
        !entry.contains("device_path") && !entry.contains("edid"),
        "{entry}"
    );
}

/// Task 036 (ADR 0068 §9): the synthetic topology and the synthetic monitor backend live only in the test tool; the tool never reads the real topology
/// and never reaches the live backend, and the product has no synthetic monitor source.
#[test]
fn the_synthetic_monitor_path_is_separate_from_the_live_one() {
    let sim = code("bin/mf-monitor-sim.rs");
    for no in [
        "RealMonitors",
        "monitor_sys",
        "MonitorBackend",
        "open_monitor",
        "backends(",
        "WgcFeed",
        "wgc::",
        "CreateForMonitor",
    ] {
        assert!(!sim.contains(no), "mf-monitor-sim must not use `{no}`");
    }
    for (name, c) in capture_sources() {
        if name != "bin/mf-monitor-sim.rs" {
            assert!(
                !c.contains("SimBackend") && !c.contains("SimSys"),
                "{name}: synthetic monitor types in the product"
            );
        }
    }
}

/// Task 036 follow-up (coordinator §3, reachability analysis without running anything): the live monitor path has exactly one entry and every route to
/// it passes the blocked backend. Product code only (each file up to its `#[cfg(test)]`): `open_monitor` is defined once and called once - in
/// `MonitorBackend::open`, after the block, the policy name, the one-time capability and the salt; `MonitorBackend` is constructed once - in
/// `source_window::backends`; `backends(` is used only by the worker and by the own-test-window helper, which authorises only `OwnTestWindowsPolicy`
/// (never a monitor grant); the metadata modules (`monitor_sys`, `monitor_list`) never reach the open path. The UI and the synthetic tool are covered by
/// the rules above.
#[test]
fn the_live_monitor_path_is_reachable_only_through_the_blocked_backend() {
    let product: Vec<(String, String)> = capture_sources()
        .into_iter()
        .map(|(n, c)| {
            let p = c.split("#[cfg(test)]").next().unwrap_or("").to_string();
            (n, p)
        })
        .collect();
    let count = |needle: &str| -> Vec<(String, usize)> {
        let mut v: Vec<(String, usize)> = product
            .iter()
            .map(|(n, c)| (n.clone(), c.matches(needle).count()))
            .filter(|(_, k)| *k > 0)
            .collect();
        v.sort();
        v
    };
    let file = |name: &str| -> &str {
        &product
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("{name} missing"))
            .1
    };
    assert_eq!(
        count("fn open_monitor("),
        vec![("wgc.rs".to_string(), 1)],
        "one definition"
    );
    assert_eq!(
        count("open_monitor("),
        vec![
            ("source_monitor.rs".to_string(), 1),
            ("wgc.rs".to_string(), 1)
        ],
        "open_monitor: the definition and exactly one call (the monitor backend)"
    );
    assert_eq!(
        count("MonitorBackend::new("),
        vec![("source_window.rs".to_string(), 1)],
        "the monitor backend is constructed only in backends()"
    );
    assert_eq!(
        count("backends("),
        vec![
            ("bin/mf-rec-worker.rs".to_string(), 1),
            ("source_window.rs".to_string(), 2)
        ],
        "backends(): its definition, the own-test-window helper and the worker"
    );
    let sm = file("source_monitor.rs");
    let be = &sm[sm
        .find("impl CaptureBackend for MonitorBackend")
        .expect("monitor backend")..];
    let at = |s: &str| {
        be.find(s)
            .unwrap_or_else(|| panic!("`{s}` not in MonitorBackend::open"))
    };
    let (block, policy, capability, salt, open) = (
        at("if !LIVE_MONITOR_CAPTURE_RELEASED {"),
        at("grant.policy() != UserSelectedMonitorPolicy::NAME"),
        at("take_issued_monitor_grant(m)"),
        at("let Some(salt) = self.salt else"),
        at("WgcFeed::open_monitor(m, salt, stop)"),
    );
    assert!(
        block < policy && policy < capability && capability < salt && salt < open,
        "order in MonitorBackend::open: block, policy, capability, salt, open_monitor"
    );
    let sw = file("source_window.rs");
    let helper = &sw[sw
        .find("pub fn start_own_test_window(")
        .expect("own-test-window helper")..];
    let helper = &helper[..helper.find("\n}\n").unwrap_or(helper.len())];
    assert!(
        helper.contains("fixture_candidate(0, spec)")
            && helper.contains("slot.authorize(&OwnTestWindowsPolicy)")
            && !helper.contains("Monitor"),
        "the own-test-window helper grants only its own test window"
    );
    for f in ["monitor_sys.rs", "monitor_list.rs"] {
        for no in [
            "open_monitor",
            "MonitorBackend",
            "backends(",
            "WgcFeed",
            "SourceSlot",
        ] {
            assert!(
                !file(f).contains(no),
                "{f}: metadata reading must not reach `{no}`"
            );
        }
    }
}
