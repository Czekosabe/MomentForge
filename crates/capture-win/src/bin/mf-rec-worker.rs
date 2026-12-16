#![forbid(unsafe_code)]
//! The recording worker (Task 027; the common source model since Task 033): records ONE source chosen from a list of candidates, through the source
//! model of `recording_core::source` (discovery -> selection -> grant -> start), the window backend of this crate and the recording core.
//!
//! ```text
//! mf-rec-worker --ffmpeg <ffmpeg.exe> --out <new folder>
//!               ( --pid <pid> --hwnd <handle> --created <process creation FILETIME> --nonce <hex>      one test window, selected
//!               | --candidate <spec> [--candidate <spec> ...] --select <id> )                         a list, and the user's choice (id = position)
//!               [--seconds 30] [--fps 30] [--kbps 8000] [--encoder nvenc|amf|openh264] [--queue 8] [--grace-ms 2000] [--session name]
//!               [--scope own:<pid>:<created>[+...]|session] [--confirmed <identity>] [--peer <pid>:<created> ...]
//! <spec> = window:<pid>:<hwnd>:<created>:<nonce>          one of OUR test windows (identity from its READY line; nothing is enumerated)
//!        | user-window:<pid>:<hwnd>:<created>             a window the USER chose in the window picker (Task 034): the worker describes it itself, with
//!                                                         the rules of `--scope` (required), and records it only with `--confirmed` = exactly that identity
//!        | game:<pid>:<hwnd>:<created>:<nonce>:<exe>      a stand-in game over a test window (refused by the policy: D-149)
//!        | monitor:<device>:<adapter luid>:<output>       a stand-in monitor, never enumerated or captured (refused by the window policies)
//!        | user-monitor:<identity>                         a monitor the USER chose (Task 036, ADR 0068; identity = `monitor_list::identity_arg`): the
//!                                                         worker describes it itself from a fresh topology reading (metadata only) with `--id-salt`
//!                                                         (required), and grants it only with `--confirmed` = exactly that identity. The live monitor
//!                                                         backend is BLOCKED: the start is refused before any capture item (`MONITOR-ITEMS attempted=0`)
//! ```
//! `mf-rec-worker --list-monitors --id-salt <hex>` (Task 036) prints `MONITORS entries=.. available=.. problem=.. released=..` (released = the compiled live-capture block; measurements refuse to start a monitor unless it is false) and one `MONITOR id=<identity>
//! primary=.. availability=..` line per monitor of the topology (metadata only; the identity holds the GDI name, the handle and salted hashes, no device
//! data) and ends; nothing is selected or captured.
//! Control: one line `STOP` on stdin ends the recording in an orderly way (end of stdin does the same). Output on stdout, one line each: `CANDIDATE ..` per
//! entry, `SELECTED id=..`, `AUTHORIZED policy=..`, `REFUSED <stage>: <why>` (nothing was created), `STARTED pid=.. size=WxH`, `SOURCE <json>` (the source
//! slot at the end), `ENDED <json report>`. Exit code: 0 = finished without any fault, 1 = ended with a fault or with a source that was lost, 2 = bad
//! command line, 3 = source refused. The worker never selects another source: a lost source ends the recording after the grace period, and a window that
//! comes back as another identity (re-created, recycled handle or process id) is never recorded. It records no audio (Phase 06-C).
//! While recording (Task 034) it prints `CAPTURING first-picture` when the first picture of the source arrived through the source model, and
//! `STATE lost` / `STATE active` / `STATE rejected-return` when the source is lost or comes back. Titles are never printed.
//! Start-up (Task 041, ADR 0071): `ENCODER-INIT ms=..` (the priming picture is in the encoder's pipe; the encoder opens), `ENCODER-READY ms=..` (the encoder
//! helper wrote a valid file header), `RECORDING ms=..` (the common time axis is published: only now does the session record); `ms` = time since the start of
//! the recording call. `CAPTURING first-picture` says only that the source delivered; it is NOT "recording". The `ENDED` report carries the measured
//! start-up (`startup`).

use capture_win::identity::TargetSpec;
use capture_win::monitor_list::{self, IdSalt, RealMonitors};
use capture_win::source_monitor::{self, UserSelectedMonitorPolicy, monitor_candidate};
use capture_win::source_window::{
    OwnTestWindowsPolicy, UserChoice, UserSelectedWindowPolicy, backends, fixture_candidate,
    user_window_candidate,
};
use capture_win::window_list::ListScope;
use capture_win::{arg_value, report_json};
use recording_core::encode::VideoEncoderKind;
use recording_core::feed::{BufferPool, FeedEvent, FeedStats, FrameFeed};
use recording_core::pipeline::{SyntheticConfig, run_live};
use recording_core::session::SourceBinding;
use recording_core::session::StopReason;
use recording_core::source::SourcePolicy;
use recording_core::source::{
    Availability, Candidate, EndReason, GameIdentity, MonitorIdentity, SlotFeed, SlotState,
    SourceIdentity, SourceSlot,
};
use recording_core::startup::StartupPhase;
use recording_core::time::Fps;
use std::io::BufRead;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn num<T: std::str::FromStr>(args: &[String], key: &str, default: T) -> Result<T, String> {
    match arg_value(args, key) {
        None => Ok(default),
        Some(v) => v
            .parse()
            .map_err(|_| format!("{key}: invalid number {v:?}")),
    }
}

/// Every value of a repeatable `--key value` option, in order.
fn all_values(args: &[String], key: &str) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == key)
        .map(|w| w[1].clone())
        .collect()
}

fn window_spec(parts: &[&str]) -> Result<TargetSpec, String> {
    if parts.len() != 4 {
        return Err("candidate: a window is pid:hwnd:created:nonce".into());
    }
    let n = |i: usize, what: &str| -> Result<u64, String> {
        parts
            .get(i)
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| format!("candidate: invalid {what}"))
    };
    Ok(TargetSpec {
        pid: u32::try_from(n(0, "process id")?).map_err(|_| "candidate: invalid process id")?,
        hwnd: n(1, "window handle")?,
        created: n(2, "creation time")?,
        nonce: parts
            .get(3)
            .ok_or("candidate: the nonce is missing")?
            .to_string(),
    })
}

/// One `--candidate` entry -> a candidate of the list. Test windows: the caller states the identity, the backend proves it. A window the user chose: the
/// worker describes it itself inside `scope` (nothing outside the scope is read).
fn candidate(
    id: u32,
    spec: &str,
    scope: Option<&ListScope>,
    salt: Option<IdSalt>,
) -> Result<Candidate, String> {
    let parts: Vec<&str> = spec.split(':').collect();
    match parts.first().copied() {
        Some("user-monitor") => {
            let salt = salt.ok_or("candidate: a user-monitor needs --id-salt")?;
            let wanted = monitor_list::parse_identity_arg(&spec["user-monitor:".len()..])?;
            // described from a fresh reading of the topology (metadata only); an identity that is not there now is still an entry, refused explicitly
            let list = monitor_list::list_monitors(&RealMonitors, salt);
            Ok(match list.entries.iter().find(|e| e.identity == wanted) {
                Some(e) => monitor_candidate(id, e),
                None => Candidate {
                    id,
                    identity: SourceIdentity::Monitor(wanted),
                    label: "monitor wybrany przez użytkownika".into(),
                    availability: Availability::Gone(
                        "the monitor is not in the current topology with this identity".into(),
                    ),
                },
            })
        }
        Some("window") => Ok(fixture_candidate(id, &window_spec(&parts[1..])?)),
        Some("user-window") => {
            let scope = scope.ok_or("candidate: a user-window needs --scope")?;
            if parts.len() != 4 {
                return Err("candidate: a user-window is pid:hwnd:created".into());
            }
            let n = |i: usize, what: &str| -> Result<u64, String> {
                parts[i]
                    .parse()
                    .map_err(|_| format!("candidate: invalid {what}"))
            };
            let pid =
                u32::try_from(n(1, "process id")?).map_err(|_| "candidate: invalid process id")?;
            match user_window_candidate(
                id,
                scope,
                pid,
                n(2, "window handle")?,
                n(3, "creation time")?,
            ) {
                Ok(c) => Ok(c),
                // not describable now: still an entry of the list, so that the selection refuses it explicitly (nothing is guessed)
                Err(why) => Ok(Candidate {
                    id,
                    identity: SourceIdentity::Window(recording_core::source::WindowIdentity {
                        binding: SourceBinding {
                            pid,
                            hwnd: n(2, "window handle")?,
                            created: n(3, "creation time")?,
                        },
                        // complete but unmatchable: the selection refuses it with the real reason (`Gone`), never as "partial"
                        class: "(not describable)".into(),
                        token: format!("{}unknown", capture_win::identity::USER_TOKEN_PREFIX),
                    }),
                    label: "user-selected window".into(),
                    availability: Availability::Gone(why.to_string()),
                }),
            }
        }
        Some("game") => {
            // the executable is the rest of the entry (a path may contain ':')
            let g: Vec<&str> = spec.splitn(6, ':').collect();
            if g.len() != 6 || g[5].is_empty() {
                return Err("candidate: a game is pid:hwnd:created:nonce:exe".into());
            }
            let w = fixture_candidate(id, &window_spec(&g[1..5])?);
            let SourceIdentity::Window(window) = w.identity else {
                return Err("candidate: not a window".into());
            };
            Ok(Candidate {
                identity: SourceIdentity::Game(GameIdentity {
                    window,
                    executable: g[5].to_string(),
                }),
                label: format!("stand-in game {}", w.label),
                ..w
            })
        }
        Some("monitor") if parts.len() != 4 => {
            Err("candidate: a monitor is device:luid:output".into())
        }
        Some("monitor") => Ok(Candidate {
            id,
            identity: SourceIdentity::Monitor(MonitorIdentity::stand_in(
                parts.get(1).ok_or("candidate: the device is missing")?,
                parts
                    .get(2)
                    .and_then(|v| v.parse().ok())
                    .ok_or("candidate: invalid adapter luid")?,
                parts
                    .get(3)
                    .and_then(|v| v.parse().ok())
                    .ok_or("candidate: invalid output")?,
            )),
            label: "stand-in monitor (never enumerated, never captured)".into(),
            availability: Availability::Available,
        }),
        _ => Err(format!("candidate: unknown kind in {spec:?}")),
    }
}

fn availability_text(a: &Availability) -> String {
    match a {
        Availability::Available => "available".into(),
        Availability::Hidden(w) => format!("hidden ({w})"),
        Availability::Gone(w) => format!("gone ({w})"),
        Availability::Unsupported(w) => format!("unsupported ({w})"),
    }
}

fn json_str(s: &str) -> String {
    format!("{s:?}")
}

/// The source slot at the end of the recording, as one line of JSON; with the session's own counters, whether the two agree.
fn slot_json(s: &SourceSlot, session: Option<&recording_core::session::SourceStats>) -> String {
    let c = s.counters();
    let state = match s.state() {
        SlotState::Ended(r) => format!("Ended({r:?})"),
        other => format!("{other:?}"),
    };
    let (kind, binding) = s
        .selected()
        .map_or(("none".to_string(), "null".to_string()), |c| {
            (
                format!("{:?}", c.kind()),
                c.identity.session_binding().map_or("null".into(), |b| {
                    format!(
                        "{{\"pid\":{},\"created\":{},\"hwnd\":{}}}",
                        b.pid, b.created, b.hwnd
                    )
                }),
            )
        });
    let history: Vec<String> = s
        .history()
        .iter()
        .map(|h| json_str(&format!("{h:?}")))
        .collect();
    format!(
        "{{\"state\":{},\"kind\":{},\"binding\":{binding},\"selected_id\":{},\"losses\":{},\"resumes\":{},\"rejected_returns\":{},\"late_returns\":{},\"refusals\":{},\"session\":{},\"agrees_with_session\":{},\"history\":[{}]}}",
        json_str(&state),
        json_str(&kind),
        s.selected().map_or("null".into(), |c| c.id.to_string()),
        c.losses,
        c.resumes,
        c.rejected_returns,
        c.late_returns,
        c.refusals,
        session.map_or("null".into(), |t| format!(
            "{{\"losses\":{},\"resumes\":{},\"rejected_rebinds\":{}}}",
            t.losses, t.resumes, t.rejected_rebinds
        )),
        session.map_or("null".into(), |t| (t.losses == c.losses
            && t.resumes == c.resumes)
            .to_string()),
        history.join(",")
    )
}

/// Reports the live state of the source to the supervisor (the window picker): the first picture that really arrived, losses and returns.
struct LiveReport {
    inner: Box<dyn FrameFeed>,
    slot: Arc<Mutex<SourceSlot>>,
    first: bool,
}

impl FrameFeed for LiveReport {
    fn binding(&self) -> SourceBinding {
        self.inner.binding()
    }
    fn begin(&mut self, pool: Arc<BufferPool>) -> Result<(), recording_core::RecError> {
        self.inner.begin(pool)
    }
    fn next(&mut self, timeout: Duration) -> FeedEvent {
        let ev = self.inner.next(timeout);
        match &ev {
            FeedEvent::Picture { .. } if self.first => {
                self.first = false;
                println!("CAPTURING first-picture");
            }
            FeedEvent::Lost => println!("STATE lost"),
            FeedEvent::Returned(_) => {
                let active = self
                    .slot
                    .lock()
                    .is_ok_and(|s| matches!(s.state(), SlotState::Active));
                println!(
                    "STATE {}",
                    if active { "active" } else { "rejected-return" }
                );
            }
            _ => {}
        }
        ev
    }
    fn phase(&mut self, phase: StartupPhase, since_start_us: u64) {
        // Task 041, ADR 0071: the supervisor learns how far the start-up has got. `RECORDING` is printed only when the time axis is published.
        println!(
            "{} ms={:.1}",
            phase.line_word(),
            since_start_us as f64 / 1000.0
        );
        self.inner.phase(phase, since_start_us);
    }
    fn stats(&self) -> FeedStats {
        self.inner.stats()
    }
    fn picture_size(&self) -> Option<(u32, u32)> {
        self.inner.picture_size()
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    let req = |k: &str| arg_value(args, k).ok_or_else(|| format!("{k} is required"));
    // own test processes whose windows the nonce uniqueness scan may read (Task 034: never the windows of other applications)
    let mut peers = Vec::new();
    for p in all_values(args, "--peer") {
        let (a, b) = p.split_once(':').ok_or("--peer: pid:created")?;
        peers.push((
            a.parse().map_err(|_| "--peer: invalid process id")?,
            b.parse().map_err(|_| "--peer: invalid creation time")?,
        ));
    }
    capture_win::identity::declare_own_peers(peers);
    // Task 036: the monitors of the display topology (metadata only, never a picture), with identities salted by `--id-salt`; nothing is selected
    if args.iter().any(|a| a == "--list-monitors") {
        let salt = IdSalt::parse(&req("--id-salt")?)?;
        let l = monitor_list::list_monitors(&RealMonitors, salt);
        println!(
            "MONITORS entries={} available={} problem={} released={}",
            l.entries.len(),
            l.entries
                .iter()
                .filter(|e| e.availability == Availability::Available)
                .count(),
            l.problem.is_some(),
            capture_win::source_monitor::live_monitor_capture_released()
        );
        for e in &l.entries {
            println!(
                "MONITOR id={} primary={} availability={}",
                monitor_list::identity_arg(&e.identity),
                e.primary,
                availability_text(&e.availability)
            );
        }
        return Ok(ExitCode::SUCCESS);
    }
    let scope = match arg_value(args, "--scope") {
        Some(s) => Some(ListScope::parse(&s)?),
        None => None,
    };
    let salt = match arg_value(args, "--id-salt") {
        Some(s) => Some(IdSalt::parse(&s)?),
        None => None,
    };
    // discovery: the list of candidates (one test window from the legacy options, or the `--candidate` list)
    let mut specs = all_values(args, "--candidate");
    if specs.is_empty() {
        specs.push(format!(
            "window:{}:{}:{}:{}",
            req("--pid")?,
            req("--hwnd")?,
            req("--created")?,
            req("--nonce")?
        ));
    } else if ["--pid", "--hwnd", "--created", "--nonce"]
        .iter()
        .any(|k| arg_value(args, k).is_some())
    {
        return Err(
            "give either --candidate entries or --pid/--hwnd/--created/--nonce, not both".into(),
        );
    }
    let mut list = Vec::new();
    for (i, s) in specs.iter().enumerate() {
        let c = candidate(
            u32::try_from(i).map_err(|_| "too many candidates")?,
            s,
            scope.as_ref(),
            salt,
        )?;
        println!(
            "CANDIDATE id={} kind={:?} availability={} label={}",
            c.id,
            c.kind(),
            availability_text(&c.availability),
            json_str(&c.label)
        );
        list.push(c);
    }
    let select: u32 = match arg_value(args, "--select") {
        Some(v) => v.parse().map_err(|_| "--select: invalid number")?,
        None if list.len() == 1 => 0,
        None => return Err("--select is required with more than one candidate".into()),
    };
    let ffmpeg = PathBuf::from(req("--ffmpeg")?);
    let out_dir = PathBuf::from(req("--out")?);
    let seconds: u64 = num(args, "--seconds", 30)?;
    let fps_n: u32 = num(args, "--fps", 30)?;
    let fps = Fps::new(fps_n, 1).map_err(|e| e.to_string())?;
    let encoder = match arg_value(args, "--encoder").as_deref().unwrap_or("nvenc") {
        "nvenc" => VideoEncoderKind::Nvenc,
        "amf" => VideoEncoderKind::Amf,
        "openh264" => VideoEncoderKind::OpenH264,
        other => return Err(format!("unknown encoder {other:?}")),
    };
    if seconds == 0 || seconds > 300 {
        return Err("--seconds must be 1..=300 (the authorised longest run)".into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            for line in stdin.lock().lines() {
                match line {
                    Ok(l) if l.trim() == "STOP" => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            stop.store(true, Ordering::Relaxed); // STOP or end of input: an orderly stop either way
        });
    }
    // `--trace <file>`: a bounded per-picture trace of the pipeline (a measurement aid, off by default)
    let trace_path = arg_value(args, "--trace").map(PathBuf::from);
    if trace_path.is_some() {
        capture_win::clock::enable_trace();
    }
    // the probe of the encoder helper and of this process (only with the trace; Task 028 round 2)
    let probe_stop = Arc::new(AtomicBool::new(false));
    let probe = capture_win::probe::spawn(Arc::clone(&probe_stop));
    // selection -> grant -> start: three separate steps; only the last one can open a capture, and only for the granted identity
    // the slot uses the grace period of the session: it never shows a resume the session refused
    let grace_ms: u64 = num(args, "--grace-ms", 2000)?;
    let mut slot = SourceSlot::new().with_lost_grace_ms(grace_ms);
    if let Err(r) = slot.select(&list, select) {
        println!("REFUSED select: {r}");
        return Ok(ExitCode::from(3));
    }
    println!("SELECTED id={select}");
    // a window the user chose is granted only by the window picker policy, with the user's explicit choice; test windows by their own policy
    let user_monitor = specs.iter().any(|s| s.starts_with("user-monitor:"));
    let user_window = specs.iter().any(|s| s.starts_with("user-window:"));
    if user_monitor && user_window {
        return Err("give user-window or user-monitor entries, not both".into());
    }
    let policy: Box<dyn SourcePolicy> = if user_monitor {
        // a monitor the user chose: granted only by the monitor policy, with the user's explicit confirmation of exactly that identity
        let choice = match arg_value(args, "--confirmed") {
            Some(c) => Some(monitor_list::parse_identity_arg(&c)?),
            None => None,
        };
        Box::new(UserSelectedMonitorPolicy::new(
            choice,
            Arc::new(RealMonitors),
            salt.ok_or("a user-monitor needs --id-salt")?,
        ))
    } else if user_window {
        let choice = match arg_value(args, "--confirmed") {
            Some(c) => Some(UserChoice::from_arg(&c)?),
            None => None,
        };
        Box::new(UserSelectedWindowPolicy::new(
            choice,
            scope.clone().ok_or("a user-window needs --scope")?,
        ))
    } else {
        Box::new(OwnTestWindowsPolicy)
    };
    if let Err(r) = slot.authorize(policy.as_ref()) {
        println!("REFUSED authorize: {r}");
        return Ok(ExitCode::from(3));
    }
    println!(
        "AUTHORIZED policy={} scope={}",
        slot.grant().map_or("", |g| g.policy()),
        json_str(slot.grant().map_or("", |g| g.scope()))
    );
    let feed = match slot.start(&backends(salt), Arc::clone(&stop)) {
        Ok(f) => f,
        Err(r) => {
            println!("REFUSED start: {r}");
            if user_monitor {
                // evidence of the block: no monitor capture item was attempted by this process
                println!(
                    "MONITOR-ITEMS attempted={}",
                    source_monitor::monitor_items_attempted()
                );
            }
            return Ok(ExitCode::from(3));
        }
    };
    let Some((w, h)) = feed.picture_size() else {
        println!("REFUSED start: the backend did not report the picture size");
        return Ok(ExitCode::from(3));
    };
    let slot = Arc::new(Mutex::new(slot));
    let feed = SlotFeed::new(feed, Arc::clone(&slot));
    let feed = LiveReport {
        inner: Box::new(feed),
        slot: Arc::clone(&slot),
        first: true,
    };
    let cfg = SyntheticConfig {
        ffmpeg,
        out_dir,
        session: arg_value(args, "--session").unwrap_or_else(|| "capture".into()),
        width: w as usize,
        height: h as usize,
        fps,
        total_frames: seconds * u64::from(fps_n),
        video_kbps: num(args, "--kbps", 8000)?,
        encoder,
        audio_tracks: 0,
        sample_rate: 48_000,
        paced: true,
        queue_capacity: num(args, "--queue", 8)?,
        skip_frames: vec![],
        outage: None,
        lost_grace_ms: grace_ms,
        crash_after_frames: None,
        helper_dies_after_frames: None,
        encoder_stall_ms: 0,
        encoder_ready_ms: 0,
        audio_write_limit_bytes: None,
        hold_writer_until_source_done: false,
        audio_drift_correction: true,
        audio_placement_smoothing: true,
    };
    println!("STARTED pid={} size={w}x{h}", std::process::id());
    let r = run_live(&cfg, Box::new(feed)).map_err(|e| e.to_string());
    probe_stop.store(true, Ordering::Relaxed);
    if let Some(h) = probe {
        let _ = h.join();
    }
    // the per-picture trace (test sources only, Task 028) is written once, after the recording ended - also when it ended with an error
    if let Some(p) = &trace_path
        && let Err(e) = recording_core::trace::write_csv(p)
    {
        eprintln!("the trace could not be written: {e}");
    }
    let r = match r {
        Ok(r) => r,
        Err(e) => {
            // the recording failed: the source still ends explicitly (and is reported) before the error is passed on
            if let Ok(mut s) = slot.lock() {
                s.end(EndReason::Fault);
                println!("SOURCE {}", slot_json(&s, None));
            }
            return Err(e);
        }
    };
    if let Ok(mut s) = slot.lock() {
        s.end(match r.stop_reason {
            Some(StopReason::UserRequest) => EndReason::UserRequest,
            Some(StopReason::SourceGone) => EndReason::SourceGone,
            Some(StopReason::DiskExhausted) => EndReason::DiskExhausted,
            Some(StopReason::Fault) | None => EndReason::Fault,
        });
        println!("SOURCE {}", slot_json(&s, Some(&r.source_stats)));
    }
    println!("ENDED {}", report_json(&r));
    // a start-up that was cancelled before the time axis existed (a stop in the preparation) is not a successful recording, whatever the file holds (review M2)
    let ok = r.complete()
        && r.startup.reached_recording()
        && r.stop_reason == Some(StopReason::UserRequest);
    Ok(ExitCode::from(u8::from(!ok)))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
