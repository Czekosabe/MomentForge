#![forbid(unsafe_code)]
//! The recording worker (Task 027; the common source model since Task 033): records ONE source chosen from a list of candidates, through the source
//! model of `recording_core::source` (discovery -> selection -> grant -> start), the window backend of this crate and the recording core.
//!
//! ```text
//! mf-rec-worker --ffmpeg <ffmpeg.exe> --out <new folder>
//!               ( --pid <pid> --hwnd <handle> --created <process creation FILETIME> --nonce <hex>      one test window, selected
//!               | --candidate <spec> [--candidate <spec> ...] --select <id> )                         a list, and the user's choice (id = position)
//!               [--seconds 30] [--fps 30] [--kbps 8000] [--encoder nvenc|amf|openh264] [--queue 8] [--grace-ms 2000] [--session name]
//! <spec> = window:<pid>:<hwnd>:<created>:<nonce>          one of OUR test windows (identity from its READY line; nothing is enumerated)
//!        | game:<pid>:<hwnd>:<created>:<nonce>:<exe>      a stand-in game over a test window (refused by the policy: D-149)
//!        | monitor:<device>:<adapter luid>:<output>       a stand-in monitor, never enumerated or captured (refused: Phase 06-H)
//! ```
//! Control: one line `STOP` on stdin ends the recording in an orderly way (end of stdin does the same). Output on stdout, one line each: `CANDIDATE ..` per
//! entry, `SELECTED id=..`, `AUTHORIZED policy=..`, `REFUSED <stage>: <why>` (nothing was created), `STARTED pid=.. size=WxH`, `SOURCE <json>` (the source
//! slot at the end), `ENDED <json report>`. Exit code: 0 = finished without any fault, 1 = ended with a fault or with a source that was lost, 2 = bad
//! command line, 3 = source refused. The worker never selects another source: a lost source ends the recording after the grace period, and a window that
//! comes back as another identity (re-created, recycled handle or process id) is never recorded. It records no audio (Phase 06-C).

use capture_win::identity::TargetSpec;
use capture_win::source_window::{OwnTestWindowsPolicy, backends, fixture_candidate};
use capture_win::{arg_value, report_json};
use recording_core::encode::VideoEncoderKind;
use recording_core::pipeline::{SyntheticConfig, run_live};
use recording_core::session::StopReason;
use recording_core::source::{
    Availability, Candidate, EndReason, GameIdentity, MonitorIdentity, SlotFeed, SlotState,
    SourceIdentity, SourceSlot,
};
use recording_core::time::Fps;
use std::io::BufRead;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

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

/// One `--candidate` entry -> a candidate of the list. Nothing is enumerated: the caller states the identity, the backend proves it.
fn candidate(id: u32, spec: &str) -> Result<Candidate, String> {
    let parts: Vec<&str> = spec.split(':').collect();
    match parts.first().copied() {
        Some("window") => Ok(fixture_candidate(id, &window_spec(&parts[1..])?)),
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
            identity: SourceIdentity::Monitor(MonitorIdentity {
                device: parts
                    .get(1)
                    .ok_or("candidate: the device is missing")?
                    .to_string(),
                adapter_luid: parts
                    .get(2)
                    .and_then(|v| v.parse().ok())
                    .ok_or("candidate: invalid adapter luid")?,
                output: parts
                    .get(3)
                    .and_then(|v| v.parse().ok())
                    .ok_or("candidate: invalid output")?,
            }),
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

fn run(args: &[String]) -> Result<ExitCode, String> {
    let req = |k: &str| arg_value(args, k).ok_or_else(|| format!("{k} is required"));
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
        let c = candidate(u32::try_from(i).map_err(|_| "too many candidates")?, s)?;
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
    let policy = OwnTestWindowsPolicy;
    if let Err(r) = slot.authorize(&policy) {
        println!("REFUSED authorize: {r}");
        return Ok(ExitCode::from(3));
    }
    println!(
        "AUTHORIZED policy={} scope={}",
        slot.grant().map_or("", |g| g.policy()),
        json_str(slot.grant().map_or("", |g| g.scope()))
    );
    let feed = match slot.start(&backends(), Arc::clone(&stop)) {
        Ok(f) => f,
        Err(r) => {
            println!("REFUSED start: {r}");
            return Ok(ExitCode::from(3));
        }
    };
    let Some((w, h)) = feed.picture_size() else {
        println!("REFUSED start: the backend did not report the picture size");
        return Ok(ExitCode::from(3));
    };
    let slot = Arc::new(Mutex::new(slot));
    let feed = SlotFeed::new(feed, Arc::clone(&slot));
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
    let ok = r.complete() && r.stop_reason == Some(StopReason::UserRequest);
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
