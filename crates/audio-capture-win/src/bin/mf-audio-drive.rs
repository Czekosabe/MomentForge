#![forbid(unsafe_code)]
//! Test driver of Task 029 (independent process audio capture). Starts the test-tone generators and the recording worker in a Job Object (nothing
//! survives the driver), runs one scenario, then checks the FINISHED FILE independently (`audio_capture_win::analysis`: decoded by FFmpeg, measured
//! without any code of the recorder) and the worker's accounting.
//!
//! ```text
//! mf-audio-drive <scenario> --ffmpeg F --ffprobe P --out DIR [--seconds 10 (1..=280)] [--fps 30] [--encoder nvenc] [--w 1280 --h 720]
//! scenarios: a-alone b-alone ab abc child stop-one patterns late repeat av video-lost
//!            neg-not-allowed neg-wrong-created neg-dead neg-wrong-hash neg-uncontrolled neg-same-twice exit-early fault-disk
//!            Task 030: neg-orphan sim-drift sim-drift-nocorr (--sim-ppm P, |P| <= 300) sim-fault (--sim-fault KIND) bench-correction
//!            Task 031: sim-place-smooth sim-place-hard sim-place-smooth-kind sim-place-hard-kind (--sim-ppm P, |P| <= 3000)
//! ```
//! Prints `RESULT {json}`; exit 0 = every check of the scenario passed, 1 = a check failed, 2 = the scenario could not run.
//!
//! Task 030 (Phase 06-D; registered BEFORE the official runs of generation aud-g4; the Task 029 thresholds below are unchanged and apply to every
//! scenario unless a line here says otherwise; docs/phases/AUDIO_CLOCK_RESILIENCE.md):
//! * neg-orphan: A's authorised child K starts our own test window (not on the audio allow-list) and ends at once - the window is an orphan of A's tree.
//!   Track 0 must end as an explicit loss naming the foreign process (`orphan-detected`, `lost-during-recording`), nothing of A or K may come back on
//!   track 0 later although the window ends and later checks would pass (`loss-persists`: every window from 1 s after the loss >= 60 dB below the
//!   reference), track 1 (B) continues with every check; track 0's coverage / usable-window checks do not apply after the loss.
//! * sim-drift: track 0 = generator A (real), track 1 = a SIMULATED source with its own clock (--sim-ppm, default 250) and +-200 us time stamp jitter,
//!   tone of role B, markers on exact QPC seconds; picture = the D3D test window. The simulated source has no render/capture path, so the CONSTANT
//!   offset between it and the real chain (development: 28-34 ms - the latency of the real chain) is not judged: `tracks-sync` and `av1-median/max`
//!   are replaced by their drift parts (`tracks-sync-drift`, `av1-drift-thirds`, <= 5 ms), and the simulated track is judged ABSOLUTELY on the QPC
//!   clock: |median marker offset| <= 2 ms, every marker within 2 ms of the median, drift of the means of the thirds <= 1 ms (`sim-marker-*`).
//!   Correction (worker report, track 1): engaged (|ppm| >= 50), gap + overlap events <= 1, |correction| <= 1000 ppm, no clipped sample; with
//!   |ppm| < 10: nothing resampled. `sim-net-correction` (|ppm| >= 50; tightened after the independent review, before any official run - the first
//!   form, 20 % + 96 frames, could not fail in short runs): the frames removed in total (resampler net + overlap drops - gap silence) are within
//!   10 % + 24 frames of ppm * 48000 * video seconds, AND the run must be able to tell a correction from none (|ideal| at least twice that
//!   tolerance, i.e. at least 60 s at 50 ppm and 30 s at 100 ppm); a run too short to discriminate FAILS (never PASS). --sim-ppm is limited to +-300: beyond that more than
//!   one placement event happens before the fit is reliable (5 s), so `sim-placement-events` would fail by construction.
//! * sim-drift-nocorr: the same with placement only (the control): nothing resampled; its markers are reported, not judged.
//!   Task 031: it keeps the hard placement of Task 030 (`--no-placement-smoothing`), so it stays the historical control of aud-g4.
//! * sim-fault: track 0 = generator A (real), track 1 = a simulated source with ONE injected fault (synthetic picture): lost-device, lost-format,
//!   lost-capture (explicit loss with a "simulated" reason; `fault-nothing-after-loss`: placed frames <= the loss time + 100 ms, AND in the file no
//!   window of track 1 from 1 s after the loss has B less than 60 dB below the track's reference - tightened after the independent review, the first
//!   form compared delivered with file frames and could not fail), lost-activation (lost before any packet: explicit reason, nothing delivered or
//!   placed, track 0 not lost; whether the loss gets a time on the timeline depends on whether the video origin exists yet, so `lost-sources` is
//!   replaced by `lost-activation-sources`), disc (50 ms never delivered: >= 1 discontinuity and gap event, 2400 +- 200 frames of gap), badts / untimed / tserr (counted), stall
//!   (300 ms: absorbed, no gap event), overload (the packets pile up unread for 6 s, more than the 512-packet queue: the oldest are dropped,
//!   counted, and become a gap), hang (never delivers: the whole track is silence, lead + tail). Track 0 keeps every check; track 1 keeps accounting and absence of foreign roles (for faults that create gaps: outside the
//!   windows where B dips 3 dB below its reference); its coverage / usable / continuity checks do not apply.
//! * bench-correction: CPU time of placement only, placement with correction and pass-through over 600 s of simulated audio (reported, no threshold).
//!   Task 031: also placement with many events (2500 ppm) without and with smoothing (`events-plain`, `events-smoothed`; reported, no threshold).
//!
//! Task 031 (L-240; registered BEFORE the official runs of generation aud-g5, docs/phases/AUDIO_QUALITY_SOURCE_TRUST.md; every Task 029 / 030 threshold
//! is unchanged). Official at --sim-ppm 2500 (a fast source: overlaps) and -2500 (a slow source: gaps), -SimSeconds each:
//! * sim-place-smooth (FIRST FORM, registered before the first development run and unchanged since): like sim-drift-nocorr (placement only, no drift
//!   correction) with the default placement smoothing, a source fast enough to force many placement events. Judged: every Task 029 check of both
//!   tracks INCLUDING the absence of every foreign role on track 1 in every usable window (60 dB below the reference); `place-events-exercised`
//!   (>= 20 events, all of them in the worker's event log, none dropped from it), `place-smoothed` (every logged event smoothed, frames > 0),
//!   `place-crosstalk-outside-events` (windows more than one window away from any logged event: highest foreign role <= reference - 60 dB: crosstalk
//!   of a real foreign source) and `place-splatter-at-events` (windows of a logged event +-1: the same 60 dB: splatter of the track's own signal).
//!   The first development series showed gaps at 49..52 dB in the decoded file (sample level before the codec: 86..88 dB; the codec turns the smoothed
//!   dip of a silence gap into own-signal components whatever the ramp; diagnosis in the phase report): at -2500 this form is expected to FAIL; it
//!   is run unchanged and its result is kept.
//! * sim-place-hard (FIRST FORM): the same with `--no-placement-smoothing` (the discriminating control): `place-hard-unsmoothed`,
//!   `place-events-exercised`, `place-crosstalk-outside-events` (judged: hard cuts must not look like crosstalk away from events) and
//!   `place-control-splatter-visible` (some event window exceeds reference - 60 dB: the measurement sees splatter); the all-window track-1 absence
//!   checks are reported (`track1_absence_all_windows_reported`), not judged.
//! * sim-place-smooth-kind / sim-place-hard-kind (NEW scenarios, registered after the first development series - AGENTS.md 4e.1: a changed
//!   criterion is a new scenario): the same checks, but each event window is judged by the kind of event in it: a window within one window of a gap
//!   (or a loss) at PLACE_GAP_SPLATTER_DB = 45 dB, a window near overlaps only at 60 dB (a crossfade keeps the envelope flat). smooth-kind: every event
//!   window within its limit; the all-window track-1 absence checks are judged when the run has no gap window, else reported (the event windows are
//!   judged by their limits and the rest by `place-crosstalk-outside-events`, as the gap faults of sim-fault in Task 030). hard-kind: some event
//!   window exceeds its own limit. Crosstalk away from events stays 60 dB in every form; the sample-level test (placement_spectrum.rs) stays 60 dB
//!   for gaps and overlaps.
//!
//! Acceptance thresholds (registered before the official runs, Task 029 §10; see docs/phases/PROCESS_AUDIO_CAPTURE.md):
//! * levels are judged RELATIVE to the track itself (the captured level of a -30 dBFS tone depends on the audio engine's path - the first run measured
//!   -40.5 dBFS - and the owner's volume and devices are never touched): the reference level of a track is the 90th percentile of its expected role(s);
//! * an expected role is PRESENT when that reference is at least -60 dBFS and at least 40 dB above the noise reference (2330 Hz) of the track;
//! * a foreign role is ABSENT when its highest 100 ms level (click windows excluded) is at least 60 dB below the reference level (crosstalk <= -60 dB;
//!   for a track without an expected role: at most -90 dBFS);
//! * the decoded length of every track equals the decoded length of the video within 50 ms;
//! * inter-track timeline: the clicks of two tracks (both generators click on whole QPC seconds of their mix time) differ by at most 20 ms (median, the
//!   A/V budget of the proposal) and drift by at most 5 ms over the run. The tentative 5 ms of the first development runs was replaced before any
//!   official run: process loopback time stamps carry a constant per-stream offset that the recorder cannot observe (development runs: -6.5..+6 ms
//!   between two streams, no drift; docs/KNOWN_ISSUES.md);
//! * A/V: |median| <= 20 ms, max |offset| <= 40 ms (both after nothing is subtracted), drift of the offset <= 5 ms over the run;
//! * "drift over the run" (both above) = median of the last third of the offsets minus the median of the first third (at least 6 pairs; fewer = FAIL).
//!   Fixed before the official runs: the least-squares slope first used was moved by +-15 ms by one or two start-up flashes that reached the video one
//!   frame late (development, 8 and 15 s at 1080p60); the slope is still reported (`slope_drift_ms`). The limits are unchanged;
//! * A/V drift (fixed before the official runs): a flash is seen at frame resolution only, and each A/V offset takes one of two values a whole frame
//!   apart (16.7 ms at 60 fps; development: +10 / -7 ms alternating through a 12 s run) - a 5 ms drift cannot be resolved from a few pairs. The A/V
//!   drift is the difference of the MEANS of the last and the first third (the quantisation averages out) and is judged only with >= 120 pairs (the long
//!   run); shorter runs report it (`av.drift_ms`). The A/V median and maximum are judged in every run;
//! * the worker accounts every track (`audio_accounted`), finalises the file, reports no overflow and no detached thread, and no process is left over;
//! * added after the independent review, BEFORE any official run: per track, inserted gap silence + dropped overlap <= 0.5 % of the track and packets with
//!   a time stamp error or without data <= 1 % of the packets (`continuity`); every expected continuous tone is within 20 dB of its reference in >= 99 %
//!   of the windows between its first and last occurrence (`coverage`; not for the gated / paused tones of `patterns`); the absence of foreign signals is
//!   judged on >= 50 % of the windows (`usable-windows`); markers (clicks, flashes) are skipped on QPC seconds divisible by 5, and every marker found must
//!   map to a QPC second that is not skipped, with at most one missing in its span (`markers`: detects shifts by whole seconds and dropouts).

use audio_capture_win::analysis::{self, TrackLevels};
use audio_capture_win::{arg_value, json_str};
use proc_job::{Job, ProcessIdentity, spawn_in_job};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

const MIN_PRESENT_DBFS: f64 = -60.0;
const ABOVE_NOISE_DB: f64 = 40.0;
const CROSSTALK_DB: f64 = 60.0;
const ABSENT_DBFS: f64 = -90.0;
const LEN_TOL_MS: f64 = 50.0;
const TRACK_SYNC_MS: f64 = 20.0;
const AV_MEDIAN_MS: f64 = 20.0;
const AV_MAX_MS: f64 = 40.0;
const DRIFT_MS: f64 = 5.0;
const AV_DRIFT_MIN_PAIRS: usize = 120;
const CONTINUITY_GAP_SHARE: f64 = 0.005;
const CONTINUITY_BAD_PACKET_SHARE: f64 = 0.01;
const COVERAGE: f64 = 0.99;
const COVERAGE_BELOW_DB: f64 = 20.0;
const MIN_USABLE_SHARE: f64 = 0.5;
/// Task 030: placement events (gap + overlap) the drift-corrected simulated track may have over a whole run (the start-up before the fit is reliable).
const SIM_MAX_EVENTS: f64 = 1.0;
/// Task 031: the fewest placement events a `sim-place-*` run must contain (a 2500 ppm source makes about 74 a minute).
const PLACE_MIN_EVENTS: f64 = 20.0;
/// Task 031: how far below the reference the foreign roles must stay in the windows of GAP events of `sim-place-smooth` (in the decoded file). Set in
/// the pre-freeze development series, before any official run: the codec (AAC 128k) turns the smoothed dip of a silence gap into -50..-56 dB of the
/// track's own signal whatever the ramp (10, 15, 20 ms), while the same track before the codec is 86..88 dB clean and hard gaps are 38..42 dB
/// (perf-results/task031/diag). Overlaps keep CROSSTALK_DB; crosstalk away from events keeps CROSSTALK_DB.
const PLACE_GAP_SPLATTER_DB: f64 = 45.0;
/// Task 030: the markers of the drift-corrected simulated track on the QPC clock: |median| offset from the whole second, largest deviation from the
/// median, and drift (means of the thirds), in ms. Placement alone keeps the track within the 2 ms tolerance; the correction must do better.
const SIM_PHASE_MS: f64 = 2.0;
const SIM_SPREAD_MS: f64 = 2.0;
const SIM_DRIFT_MS: f64 = 1.0;

/// Whether the expected tones of the scenario are continuous (the coverage check applies); false only for the gated / paused tones of `patterns`.
static CONTINUOUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

fn nonce() -> String {
    let mut h = RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    h.write_u32(std::process::id());
    let a = h.finish();
    h.write_u8(1);
    format!("{a:016x}{:016x}", h.finish())
}

fn reader(out: impl std::io::Read + Send + 'static) -> Receiver<String> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    rx
}

fn wait_prefix(rx: &Receiver<String>, prefix: &str, timeout: Duration) -> Option<String> {
    let end = Instant::now() + timeout;
    loop {
        match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(l) if l.starts_with(prefix) => return Some(l),
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
        }
    }
}

struct Proc {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    id: ProcessIdentity,
}

impl Proc {
    fn stop(&mut self) {
        if let Some(mut i) = self.stdin.take() {
            let _ = writeln!(i, "STOP");
        }
    }
    fn wait(&mut self, t: Duration) -> Option<i32> {
        let end = Instant::now() + t;
        while Instant::now() < end {
            if let Ok(Some(s)) = self.child.try_wait() {
                return s.code();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

/// Stops a generator, waits for it and keeps its final report (`DONE {json}`).
fn finish(p: &mut Proc, done: &mut Vec<String>) {
    p.stop();
    p.wait(Duration::from_secs(5));
    while let Ok(l) = p.lines.try_recv() {
        if let Some(j) = l.strip_prefix("DONE ") {
            done.push(j.to_string());
        }
    }
}

fn spawn(job: &Job, exe: &Path, args: &[String]) -> Result<Proc, String> {
    spawn_err(job, exe, args, None)
}

/// Like [`spawn`]; the standard error of the process goes to `err` (a new file) when given.
fn spawn_err(job: &Job, exe: &Path, args: &[String], err: Option<&Path>) -> Result<Proc, String> {
    let mut cmd = Command::new(exe);
    let stderr = match err {
        Some(p) => {
            Stdio::from(std::fs::File::create(p).map_err(|e| format!("{}: {e}", p.display()))?)
        }
        None => Stdio::null(),
    };
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr);
    let mut child = spawn_in_job(job, &mut cmd)?;
    let lines = reader(child.stdout.take().ok_or("no stdout")?);
    let stdin = child.stdin.take();
    let id = ProcessIdentity::of(child.id()).ok_or("the process ended at once")?;
    Ok(Proc {
        child,
        stdin,
        lines,
        id,
    })
}

fn gen_args(role: &str, seconds: u64, extra: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = ["--role", role, "--seconds", &seconds.to_string()]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    v.extend(extra.iter().map(|s| (*s).to_string()));
    v
}

fn start_gen(job: &Job, role: &str, seconds: u64, extra: &[&str]) -> Result<Proc, String> {
    let mut p = spawn(
        job,
        &exe_dir().join("mf-audiogen.exe"),
        &gen_args(role, seconds, extra),
    )?;
    wait_prefix(&p.lines, "READY", Duration::from_secs(10)).ok_or_else(|| {
        p.stop();
        format!("generator {role} did not become ready")
    })?;
    Ok(p)
}

struct Src<'a> {
    label: &'a str,
    pid: u32,
    created: u64,
    exe: PathBuf,
    sha: String,
}

struct Cfg {
    /// Task 030: the clock of the simulated source of `sim-drift*` (ppm) and the fault of `sim-fault` (see `recording_core::audio_sim`).
    sim_ppm: f64,
    sim_fault: String,
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    out: PathBuf,
    seconds: u64,
    fps: u32,
    encoder: String,
    w: u32,
    h: u32,
}

fn worker_args(c: &Cfg, dir: &Path, srcs: &[Src], allow: &str, extra: &[String]) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "--ffmpeg".into(),
        c.ffmpeg.to_string_lossy().into(),
        "--out".into(),
        dir.to_string_lossy().into(),
        "--allow".into(),
        allow.into(),
        "--seconds".into(),
        c.seconds.to_string(),
        "--fps".into(),
        c.fps.to_string(),
        "--encoder".into(),
        c.encoder.clone(),
    ];
    for s in srcs {
        for (k, v) in [
            ("--src-label", s.label.to_string()),
            ("--src-pid", s.pid.to_string()),
            ("--src-created", s.created.to_string()),
            ("--src-exe", s.exe.to_string_lossy().into()),
            ("--src-sha", s.sha.clone()),
        ] {
            a.push(k.into());
            a.push(v);
        }
    }
    a.extend(extra.iter().cloned());
    a
}

fn src<'a>(label: &'a str, p: &Proc, exe: &Path, sha: &str) -> Src<'a> {
    Src {
        label,
        pid: p.id.pid,
        created: p.id.start,
        exe: exe.to_path_buf(),
        sha: sha.into(),
    }
}

/// What one worker run produced.
struct Run {
    exit: Option<i32>,
    first: String,
    ended: Option<String>,
    wall_ms: u64,
}

/// Runs the worker; `during` is called once per 100 ms with the elapsed time (to stop a source in the middle, for example).
fn run_worker(
    job: &Job,
    args: &[String],
    limit: Duration,
    mut during: impl FnMut(Duration),
) -> Result<Run, String> {
    let t = Instant::now();
    // the worker's diagnostics go next to the recording folder (never into it: the recorder refuses a folder with foreign files only for its own names)
    let out = args
        .windows(2)
        .find(|w| w[0] == "--out")
        .map(|w| PathBuf::from(&w[1]));
    let err = out.as_ref().map(|o| o.with_extension("worker-stderr.txt"));
    if let Some(parent) = err.as_ref().and_then(|e| e.parent()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut w = spawn_err(
        job,
        &exe_dir().join("mf-audio-worker.exe"),
        args,
        err.as_deref(),
    )?;
    let first = match w.lines.recv_timeout(Duration::from_secs(20)) {
        Ok(l) => l,
        Err(_) => return Err("the worker said nothing within 20 s".into()),
    };
    let mut ended = None;
    if first.starts_with("STARTED") {
        let end = Instant::now() + limit;
        while Instant::now() < end {
            match w.lines.recv_timeout(Duration::from_millis(100)) {
                Ok(l) if l.starts_with("ENDED ") => {
                    ended = Some(l["ENDED ".len()..].to_string());
                    break;
                }
                Ok(l) if l.starts_with("REFUSED") => {
                    ended = Some(format!("{{\"refused\":{}}}", json_str(&l)));
                    break;
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => during(t.elapsed()),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }
    w.stop();
    let exit = w.wait(Duration::from_secs(30));
    Ok(Run {
        exit,
        first,
        ended,
        wall_ms: u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

/// A JSON number field of a flat JSON text (the first occurrence of `"key":`).
fn jnum(j: &str, key: &str) -> Option<f64> {
    let k = format!("\"{key}\":");
    let i = j.find(&k)? + k.len();
    let rest = &j[i..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    rest[..end].trim().parse().ok()
}
fn jbool(j: &str, key: &str) -> Option<bool> {
    let k = format!("\"{key}\":");
    let i = j.find(&k)? + k.len();
    let rest = j[i..].trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}
/// Every value of a numeric key, in order (per track).
fn jnums(j: &str, key: &str) -> Vec<f64> {
    let k = format!("\"{key}\":");
    let mut out = Vec::new();
    let mut s = j;
    while let Some(i) = s.find(&k) {
        let rest = &s[i + k.len()..];
        let end = rest.find([',', '}']).unwrap_or(rest.len());
        if let Ok(v) = rest[..end].trim().parse() {
            out.push(v);
        }
        s = &rest[end..];
    }
    out
}

struct Checks {
    items: Vec<(String, bool, String)>,
}

impl Checks {
    fn add(&mut self, name: &str, ok: bool, detail: String) {
        self.items.push((name.into(), ok, detail));
    }
    fn ok(&self) -> bool {
        !self.items.is_empty() && self.items.iter().all(|i| i.1)
    }
    fn json(&self) -> String {
        let v: Vec<String> = self
            .items
            .iter()
            .map(|(n, ok, d)| {
                format!(
                    "{{\"check\":{},\"status\":\"{}\",\"detail\":{}}}",
                    json_str(n),
                    if *ok { "PASS" } else { "FAIL" },
                    json_str(d)
                )
            })
            .collect();
        format!("[{}]", v.join(","))
    }
}

fn role_index(r: &str) -> usize {
    analysis::ROLE_HZ
        .iter()
        .position(|(n, _)| *n == r)
        .unwrap_or(0)
}

fn pct(v: &[f64], p: f64) -> f64 {
    let mut s: Vec<f64> = v.iter().map(|x| x.abs()).collect();
    s.sort_by(f64::total_cmp);
    if s.is_empty() {
        return f64::NAN;
    }
    s[((s.len() as f64 - 1.0) * p).round() as usize]
}
fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    if s.is_empty() {
        f64::NAN
    } else {
        s[s.len() / 2]
    }
}

fn p90(m: &TrackLevels, role: usize) -> f64 {
    let v: Vec<f64> = m.windows.iter().map(|w| w[role]).collect();
    let mut s = v;
    s.sort_by(f64::total_cmp);
    if s.is_empty() {
        -200.0
    } else {
        s[((s.len() as f64 - 1.0) * 0.9).round() as usize]
    }
}

/// Analyses the finished file: expected roles per track (`present`), every other role must be absent; clicks; lengths. Returns every track with its
/// reference level (see the module documentation; `None` for a track without an expected role).
fn analyse(
    c: &Cfg,
    file: &Path,
    present: &[&[&str]],
    checks: &mut Checks,
    json: &mut Vec<String>,
) -> Vec<(TrackLevels, Option<f64>)> {
    let n = match analysis::audio_stream_count(&c.ffprobe, file) {
        Ok(n) => n,
        Err(e) => {
            checks.add("file-readable", false, e);
            return Vec::new();
        }
    };
    checks.add(
        "audio-stream-count",
        n == present.len(),
        format!("{n} audio streams, expected {}", present.len()),
    );
    let video = analysis::decode_video_brightness(&c.ffmpeg, file).unwrap_or_default();
    let video_s = video.len() as f64 / f64::from(c.fps);
    json.push(format!(
        "\"video_frames\":{},\"video_s\":{video_s:.4}",
        video.len()
    ));
    let mut out = Vec::new();
    for (i, roles) in present.iter().enumerate().take(n) {
        let x = match analysis::decode_track_stereo(&c.ffmpeg, file, i) {
            Ok(x) => x,
            Err(e) => {
                checks.add(&format!("track{i}-decode"), false, e);
                continue;
            }
        };
        // per channel (Task 030, L-237); the absolute level of each channel is reported for L-232
        let m = analysis::measure_stereo(&x.0, &x.1);
        json.push(format!(
            "\"track{i}_channel_dbfs\":[{},{}]",
            channel_levels(&x.0),
            channel_levels(&x.1)
        ));
        let len_diff = (m.seconds - video_s) * 1000.0;
        checks.add(
            &format!("track{i}-length"),
            len_diff.abs() <= LEN_TOL_MS,
            format!(
                "audio {:.4} s vs video {video_s:.4} s ({len_diff:+.1} ms)",
                m.seconds
            ),
        );
        let reference = roles
            .iter()
            .map(|r| p90(&m, role_index(r)))
            .reduce(f64::max);
        // windows at an abrupt change of an EXPECTED signal (a source that stops or pauses mid-wave splatters energy into every bin of that window) are
        // excluded from the foreign-signal measurement, with their neighbours; the raw maximum is reported as well
        let nw = m.windows.len();
        let mut transition = vec![false; nw];
        for k in 1..nw {
            if roles.iter().any(|r| {
                (m.windows[k][role_index(r)] - m.windows[k - 1][role_index(r)]).abs() > 20.0
            }) {
                transition[k.saturating_sub(2)..(k + 2).min(nw)].fill(true);
            }
        }
        let transitions = transition.iter().filter(|t| **t).count();
        let used = (0..nw).filter(|k| m.usable[*k] && !transition[*k]).count();
        checks.add(
            &format!("track{i}-usable-windows"),
            nw > 0 && used as f64 >= MIN_USABLE_SHARE * nw as f64,
            format!("{used} of {nw} windows used for the absence of foreign signals"),
        );
        // coverage: between the first and the last window that holds an expected continuous tone, the tone is there in >= 99 % of the windows (a
        // dropout of the capture would show as windows far below the reference); not for the scenario with a gated / paused tone (own checks)
        if CONTINUOUS.load(std::sync::atomic::Ordering::Relaxed) {
            for r in *roles {
                let ri = role_index(r);
                let lv = p90(&m, ri);
                let on: Vec<usize> = (0..nw)
                    .filter(|k| m.windows[*k][ri] >= lv - COVERAGE_BELOW_DB)
                    .collect();
                if let (Some(a), Some(b)) = (on.first(), on.last()) {
                    let span: Vec<usize> = (*a..=*b).filter(|k| !transition[*k]).collect();
                    let held = span
                        .iter()
                        .filter(|k| m.windows[**k][ri] >= lv - COVERAGE_BELOW_DB)
                        .count();
                    checks.add(
                        &format!("track{i}-{r}-coverage"),
                        !span.is_empty() && held as f64 >= COVERAGE * span.len() as f64,
                        format!(
                            "{held} of {} windows within {COVERAGE_BELOW_DB} dB of the reference",
                            span.len()
                        ),
                    );
                }
            }
        }
        for (r, (name, _, raw_max)) in m.roles.iter().enumerate() {
            let max_used = (0..nw)
                .filter(|k| m.usable[*k] && !transition[*k])
                .map(|k| m.windows[k][r])
                .fold(-200.0f64, f64::max);
            let _ = raw_max;
            if roles.contains(&name.as_str()) {
                let lv = p90(&m, role_index(name));
                checks.add(
                    &format!("track{i}-{name}-present"),
                    lv >= MIN_PRESENT_DBFS && lv >= m.noise_median + ABOVE_NOISE_DB,
                    format!("p90 {lv:.1} dBFS (>= {MIN_PRESENT_DBFS} and >= noise {:.1} + {ABOVE_NOISE_DB})", m.noise_median),
                );
            } else {
                let limit = reference.map_or(ABSENT_DBFS, |r| r - CROSSTALK_DB);
                checks.add(
                    &format!("track{i}-{name}-absent"),
                    max_used <= limit,
                    format!(
                        "highest {max_used:.1} dBFS (<= {limit:.1}; {:.1} dB below the reference; {transitions} transition windows excluded, raw highest {raw_max:.1})",
                        reference.map_or(f64::NAN, |r| r - max_used)
                    ),
                );
            }
        }
        let roles_json: Vec<String> = m
            .roles
            .iter()
            .map(|(n, med, mx)| {
                format!("{{\"role\":\"{n}\",\"median_dbfs\":{med:.2},\"max_dbfs\":{mx:.2}}}")
            })
            .collect();
        json.push(format!(
            "\"track{i}\":{{\"seconds\":{:.4},\"reference_dbfs\":{},\"roles\":[{}],\"noise_median_dbfs\":{:.2},\"noise_max_dbfs\":{:.2},\"clicks\":{},\"excluded_windows\":{}}}",
            m.seconds,
            reference.map_or("null".into(), |r| format!("{r:.2}")),
            roles_json.join(","),
            m.noise_median,
            m.noise_max,
            m.clicks.len(),
            m.excluded_windows
        ));
        out.push((m, reference));
    }
    out
}

/// The origin of the file on the QPC clock (seconds), from the worker's report.
fn origin_s(json: &[String]) -> Option<f64> {
    json.iter()
        .find_map(|j| {
            j.strip_prefix("\"worker\":")
                .and_then(|w| jnum(w, "origin_qpc_ns"))
        })
        .map(|ns| ns / 1e9)
}

/// Inter-track timeline: the clicks of track `a` and `b` (both on whole QPC seconds).
fn track_sync(a: &TrackLevels, b: &TrackLevels, checks: &mut Checks, json: &mut Vec<String>) {
    match origin_s(json) {
        Some(o) => {
            marker_identity("track0-clicks", &a.clicks, o, checks);
            marker_identity("track1-clicks", &b.clicks, o, checks);
        }
        None => checks.add("markers", false, "the worker reported no origin".into()),
    }
    if let Some(o) = json.iter().find_map(|j| {
        j.strip_prefix("\"worker\":")
            .and_then(|w| jnum(w, "origin_qpc_ns"))
    }) {
        json.push(format!(
            "\"click_phase_ms\":[{},{}]",
            click_phase_ms(o, &a.clicks).map_or("null".into(), |v| format!("{v:.3}")),
            click_phase_ms(o, &b.clicks).map_or("null".into(), |v| format!("{v:.3}"))
        ));
    }
    let pairs = analysis::av_offsets(&b.clicks, &a.clicks);
    if pairs.len() < 3 {
        checks.add(
            "tracks-sync",
            false,
            format!("only {} click pairs", pairs.len()),
        );
        return;
    }
    let d: Vec<f64> = pairs.iter().map(|p| p.1).collect();
    let med = median(&d);
    let slope_drift = analysis::slope(&pairs).unwrap_or(f64::NAN)
        * (pairs.last().map_or(0.0, |p| p.0) - pairs[0].0);
    let drift = thirds_drift(&d).unwrap_or(f64::NAN);
    checks.add(
        "tracks-sync",
        med.abs() <= TRACK_SYNC_MS && drift.abs() <= DRIFT_MS,
        format!(
            "{} pairs, median {med:+.2} ms, max |{:.2}| ms, drift {drift:+.2} ms (least-squares {slope_drift:+.2} ms)",
            pairs.len(),
            pct(&d, 1.0)
        ),
    );
    json.push(format!("\"tracks_sync\":{{\"pairs\":{},\"median_ms\":{med:.3},\"max_abs_ms\":{:.3},\"drift_ms\":{drift:.3},\"slope_drift_ms\":{slope_drift:.3}}}", pairs.len(), pct(&d, 1.0)));
}

/// The phase of a track's clicks against the whole QPC seconds the generators click on (ms, -500..500): the absolute timing error of the track (the
/// capture time stamps and the reference of the generator together), measurable because the worker reports the origin of the file on the QPC clock.
fn click_phase_ms(origin_qpc_ns: f64, clicks: &[f64]) -> Option<f64> {
    let v: Vec<f64> = clicks
        .iter()
        .map(|c| {
            let abs_ms = (origin_qpc_ns / 1e6) + c * 1000.0;
            let r = abs_ms.rem_euclid(1000.0);
            if r > 500.0 { r - 1000.0 } else { r }
        })
        .collect();
    (!v.is_empty()).then(|| median(&v))
}

/// Drift of a series of offsets over the run: the median of its last third minus the median of its first third (robust: an isolated outlier - a flash
/// that reached the video one frame late while the capture started - cannot move it, while a least-squares slope over 15 points moves by +-15 ms).
fn thirds_drift(d: &[f64]) -> Option<f64> {
    let n = d.len() / 3;
    (n >= 2).then(|| median(&d[d.len() - n..]) - median(&d[..n]))
}

/// Like [`thirds_drift`], with the means of the thirds (for offsets quantised to whole video frames).
fn thirds_mean_drift(d: &[f64]) -> Option<f64> {
    let n = d.len() / 3;
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    (n >= 2).then(|| mean(&d[d.len() - n..]) - mean(&d[..n]))
}

/// The worker's own accounting.
fn worker_checks(
    r: &Run,
    tracks: usize,
    checks: &mut Checks,
    json: &mut Vec<String>,
    expect_lost: &[bool],
) {
    let Some(e) = &r.ended else {
        checks.add(
            "worker-ended",
            false,
            format!("first line {:?}, exit {:?}", r.first, r.exit),
        );
        return;
    };
    json.push(format!("\"worker\":{e}"));
    checks.add(
        "worker-finalized",
        jbool(e, "finalized") == Some(true) && jbool(e, "complete") == Some(true),
        format!("exit {:?}", r.exit),
    );
    checks.add(
        "audio-accounted",
        jbool(e, "audio_accounted") == Some(true),
        String::new(),
    );
    let over: f64 = jnums(e, "overflow_packets").iter().sum();
    checks.add("no-overflow", over == 0.0, format!("{over} packets"));
    checks.add(
        "no-detached",
        jnum(e, "detached") == Some(0.0),
        String::new(),
    );
    let lost = jnums(e, "lost_at_ms").len();
    let want = expect_lost.iter().filter(|x| **x).count();
    checks.add(
        "lost-sources",
        lost == want,
        format!("{lost} tracks lost, expected {want}"),
    );
    checks.add(
        "track-count",
        jnums(e, "file_frames").len() == tracks,
        String::new(),
    );
    // continuity (registered before the official runs, independent review): a counted gap or overlap is accounted, but it is still a defect of the
    // capture - per track, inserted gap silence + dropped overlap <= 0.5 % of the track, packets with a time stamp error or without data <= 1 %
    let (files, gaps, overlaps) = (
        jnums(e, "file_frames"),
        jnums(e, "gap_silence_frames"),
        jnums(e, "overlap_dropped_frames"),
    );
    let (ts, nul, pk) = (
        jnums(e, "timestamp_errors"),
        jnums(e, "null_data_packets"),
        jnums(e, "delivered_packets"),
    );
    for (i, file_frames) in files.iter().enumerate() {
        let g =
            gaps.get(i).copied().unwrap_or(f64::NAN) + overlaps.get(i).copied().unwrap_or(f64::NAN);
        let bad = ts.get(i).copied().unwrap_or(f64::NAN) + nul.get(i).copied().unwrap_or(f64::NAN);
        let packets = pk.get(i).copied().unwrap_or(0.0);
        checks.add(
            &format!("track{i}-continuity"),
            g <= CONTINUITY_GAP_SHARE * file_frames && bad <= CONTINUITY_BAD_PACKET_SHARE * packets,
            format!("gap + overlap {g} frames of {} ; time stamp errors + packets without data {bad} of {packets}", file_frames),
        );
    }
}

/// Marker identity (registered before the official runs, independent review): the generators click and the test window flashes on every whole QPC second
/// EXCEPT the seconds divisible by 5. Each onset found in the file is mapped to its QPC second through the origin of the file on the QPC clock: none may
/// fall on a skipped second (a shift of the track by whole seconds - invisible to the +-0.5 s pairing - would put some there), and at most one marker of
/// the covered span may be missing (a dropout).
fn marker_identity(name: &str, onsets: &[f64], origin_s: f64, checks: &mut Checks) {
    if onsets.len() < 3 {
        checks.add(
            &format!("{name}-markers"),
            false,
            format!("only {} markers", onsets.len()),
        );
        return;
    }
    let secs: Vec<i64> = onsets
        .iter()
        .map(|t| (origin_s + t).round() as i64)
        .collect();
    let on_skipped = secs.iter().filter(|k| k.rem_euclid(5) == 0).count();
    let (first, last) = (secs[0], secs[secs.len() - 1]);
    let expected = (first..=last).filter(|k| k.rem_euclid(5) != 0).count();
    let mut uniq = secs.clone();
    uniq.dedup();
    checks.add(
        &format!("{name}-markers"),
        on_skipped == 0 && uniq.len() + 1 >= expected,
        format!(
            "{} markers, {on_skipped} on a skipped second, {} of {expected} expected seconds",
            onsets.len(),
            uniq.len()
        ),
    );
}

fn leftovers(ids: &[ProcessIdentity]) -> usize {
    ids.iter().filter(|i| i.is_alive()).count()
}

fn run(scn: &str, c: &Cfg) -> Result<(bool, String), String> {
    let gen_exe = exe_dir().join("mf-audiogen.exe");
    let sha = player_ffmpeg::sha256::sha256_file(&gen_exe)
        .map_err(|e| format!("hash of the generator: {e}"))?;
    let dir = c.out.join(scn);
    std::fs::create_dir_all(&c.out).map_err(|e| e.to_string())?;
    if dir.exists() {
        return Err(format!(
            "{} exists; every run needs a new folder",
            dir.display()
        ));
    }
    let job = Job::new_kill_on_close().map_err(|e| format!("job: {e}"))?;
    let mut checks = Checks { items: Vec::new() };
    let mut json: Vec<String> = Vec::new();
    let mut ids: Vec<ProcessIdentity> = Vec::new();
    let mut done: Vec<String> = Vec::new();
    let file = dir.join("seg-000000.mp4");
    // the generators and the test window outlive the recording: they are started before the worker, which then needs up to ~8 s (identity checks,
    // activation, the encoder, the arming of the window capture) before the timeline starts; they are stopped as soon as the worker has ended
    let gs = c.seconds + 20;
    let click = ["--click"];
    let expect_refusal = |r: &Run, what: &str, checks: &mut Checks, json: &mut Vec<String>| {
        let e = r.ended.clone().unwrap_or_default();
        let refused = r.first.starts_with("REFUSED") || e.contains("refused");
        checks.add(
            "refused",
            refused && r.exit == Some(3),
            format!("{} / {e} / exit {:?}", r.first, r.exit),
        );
        checks.add(
            "refusal-reason",
            r.first.contains(what) || e.contains(what),
            format!("expected {what:?}"),
        );
        checks.add(
            "nothing-recorded",
            !file.exists() && !dir.join("a0.pcm").exists(),
            String::new(),
        );
        json.push(format!(
            "\"refusal\":{}",
            json_str(&format!("{} {e}", r.first))
        ));
    };
    match scn {
        "a-alone" | "b-alone" => {
            let role = if scn == "a-alone" { "A" } else { "B" };
            let mut g = start_gen(&job, role, gs, &[])?;
            ids.push(g.id);
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &[src(role, &g, &gen_exe, &sha)], &sha, &[]),
                Duration::from_secs(c.seconds + 60),
                |_| {},
            )?;
            finish(&mut g, &mut done);
            worker_checks(&r, 1, &mut checks, &mut json, &[false]);
            analyse(c, &file, &[&[role]], &mut checks, &mut json);
        }
        "ab" | "abc" | "late" => {
            let mut a = start_gen(&job, "A", gs, &click)?;
            let late = ["--click", "--delay-ms", "3000"];
            let mut b = start_gen(
                &job,
                "B",
                gs,
                if scn == "late" { &late[..] } else { &click[..] },
            )?;
            let mut d = if scn == "abc" {
                Some(start_gen(&job, "C", gs, &[])?)
            } else {
                None
            };
            ids.extend([a.id, b.id]);
            if let Some(d) = &d {
                ids.push(d.id);
            }
            let srcs = [src("A", &a, &gen_exe, &sha), src("B", &b, &gen_exe, &sha)];
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &srcs, &sha, &[]),
                Duration::from_secs(c.seconds + 60),
                |_| {},
            )?;
            for g in [Some(&mut a), Some(&mut b), d.as_mut()]
                .into_iter()
                .flatten()
            {
                finish(g, &mut done);
            }
            worker_checks(&r, 2, &mut checks, &mut json, &[false, false]);
            let t = analyse(c, &file, &[&["A"], &["B"]], &mut checks, &mut json);
            if t.len() == 2 {
                track_sync(&t[0].0, &t[1].0, &mut checks, &mut json);
            }
        }
        "child" => {
            let mut a = start_gen(&job, "A", gs, &["--spawn-child"])?;
            let mut b = start_gen(&job, "B", gs, &[])?;
            ids.extend([a.id, b.id]);
            // the child of A is part of A's tree: it must be on track 0 and nowhere else
            let srcs = [src("A", &a, &gen_exe, &sha), src("B", &b, &gen_exe, &sha)];
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &srcs, &sha, &[]),
                Duration::from_secs(c.seconds + 60),
                |_| {},
            )?;
            for g in [&mut a, &mut b] {
                finish(g, &mut done);
            }
            worker_checks(&r, 2, &mut checks, &mut json, &[false, false]);
            analyse(c, &file, &[&["A", "K"], &["B"]], &mut checks, &mut json);
        }
        "neg-orphan" => {
            // Task 030 (L-238): A's child K lives long enough to be seen by the identity watch, then starts our own test window (NOT on the audio
            // allow-list) and ends at once - the window is an ORPHAN of A's tree (its recorded parent no longer exists). The remembered tree must still
            // see it: track 0 ends as an explicit loss, track 1 (B) continues; nothing of another source is recorded.
            // the generators start a few seconds before the recording (D-201): the orphan appears about the middle of the recording
            let orphan_ms = (c.seconds * 500 + 3000).clamp(5000, 60_000).to_string();
            let mut a = start_gen(
                &job,
                "A",
                gs,
                &["--spawn-child", "--child-orphan-ms", &orphan_ms],
            )?;
            let mut b = start_gen(&job, "B", gs, &[])?;
            ids.extend([a.id, b.id]);
            let srcs = [src("A", &a, &gen_exe, &sha), src("B", &b, &gen_exe, &sha)];
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &srcs, &sha, &[]),
                Duration::from_secs(c.seconds + 60),
                |_| {},
            )?;
            for g in [&mut a, &mut b] {
                finish(g, &mut done);
            }
            worker_checks(&r, 2, &mut checks, &mut json, &[true, false]);
            let e = r.ended.clone().unwrap_or_default();
            checks.add(
                "orphan-detected",
                e.contains("in the tree of the source runs an executable that is not allowed"),
                "the loss of track 0 names the foreign process in the tree".into(),
            );
            // captured first, lost during the recording (not refused before it): the orphan appeared while the source was being recorded
            checks.add(
                "lost-during-recording",
                jnums(&e, "lost_at_ms")
                    .first()
                    .is_some_and(|v| *v >= 1000.0)
                    && !r.first.starts_with("REFUSED"),
                format!("lost at {:?} ms", jnums(&e, "lost_at_ms")),
            );
            let t = analyse(c, &file, &[&["A", "K"], &["B"]], &mut checks, &mut json);
            // the window lives 3 s and ends during the recording; A keeps playing; the identity checks would pass again - nothing of A may come back
            // on track 0 after the loss (L-238: a later passing check never releases anything). Windows are 100 ms; 1 s after the loss is skipped.
            if let (Some((t0, Some(r0))), Some(lost)) = (t.first(), jnums(&e, "lost_at_ms").first())
            {
                let from = (*lost / 100.0) as usize + 10;
                let (ai, ki) = (role_index("A"), role_index("K"));
                let after: Vec<_> = t0.windows.iter().skip(from).collect();
                let back = after
                    .iter()
                    .filter(|x| x[ai] > r0 - CROSSTALK_DB || x[ki] > r0 - CROSSTALK_DB)
                    .count();
                checks.add(
                    "loss-persists",
                    !after.is_empty() && back == 0,
                    format!(
                        "{back} of {} windows after the loss less than {CROSSTALK_DB} dB below the reference",
                        after.len()
                    ),
                );
            } else {
                checks.add(
                    "loss-persists",
                    false,
                    "track 0 not measured or not lost".into(),
                );
            }
            // track 0 legitimately ends in silence after the loss: its coverage/usable-window checks do not apply (presence, absence of other roles
            // and the continuity of the captured part still do)
            checks.items.retain(|i| {
                !(i.0.starts_with("track0-")
                    && (i.0.ends_with("-coverage") || i.0.ends_with("usable-windows")))
            });
        }
        "bench-correction" => {
            // Task 030: the cost of the drift correction, measured in this (release) binary on a simulated source: placement only vs placement with
            // the resampler engaged, 600 s of audio each; reported as CPU-time per second of audio (no threshold: a measurement)
            let mut parts = Vec::new();
            // Task 031 (L-240): placement with many events (a 2500 ppm source: an overlap about every 0.8 s) without and with smoothing
            let smooth = recording_core::audio::DEFAULT_SMOOTHING_FRAMES;
            for (name, correct, ppm, smoothing) in [
                ("placement-only", false, 250.0, 0),
                ("correction", true, 250.0, 0),
                ("pass-through", true, 0.0, 0),
                ("events-plain", false, 2500.0, 0),
                ("events-smoothed", false, 2500.0, smooth),
            ] {
                let mut src = recording_core::audio_sim::SimSource::new(
                    recording_core::audio_sim::SimSpec {
                        ppm,
                        hz: 1500.0,
                        jitter_us: 200,
                        ..Default::default()
                    },
                    0,
                );
                let mut pkts = Vec::new();
                while src.next_time_ns() < 600e9 {
                    let (p, at) = src.packet();
                    pkts.push((p, at.map(|a| a.round() as i128)));
                }
                let pl = if correct {
                    recording_core::audio::Placer::with_drift_correction(
                        48_000,
                        recording_core::audio::DEFAULT_TOLERANCE_FRAMES,
                    )
                } else {
                    recording_core::audio::Placer::new(
                        48_000,
                        recording_core::audio::DEFAULT_TOLERANCE_FRAMES,
                    )
                };
                let mut pl = pl.with_smoothing(smoothing);
                let t = std::time::Instant::now();
                for (p, at) in pkts {
                    pl.place(p, at);
                    let l = pl.end().saturating_sub(24_000);
                    drop(pl.take_ready(l));
                }
                let secs = t.elapsed().as_secs_f64();
                checks.add(
                    &format!("bench-{name}-accounted"),
                    {
                        let _ = pl.finish(pl.end());
                        pl.counters.accounted()
                    },
                    String::new(),
                );
                parts.push(format!("\"{name}\":{{\"audio_s\":600,\"cpu_s\":{secs:.4},\"core_percent\":{:.4},\"resampled_packets\":{},\"events\":{},\"smoothed_frames\":{}}}", secs / 600.0 * 100.0, pl.counters.correction_packets, pl.counters.gap_events + pl.counters.overlap_events, pl.counters.smoothing_frames));
            }
            json.push(format!("\"bench\":{{{}}}", parts.join(",")));
        }
        "sim-fault" => {
            // Task 030 §7: one real source (A) and one SIMULATED source with an injected fault; the picture is the synthetic clock (no window). Every
            // fault must end in an explicit, accounted state of track 1 only: track 0 and the picture continue, nothing is switched to another source.
            let (fault, lost) = sim_fault_spec(&c.sim_fault)?;
            let mut a = start_gen(&job, "A", gs, &[])?;
            ids.push(a.id);
            let extra = vec![
                "--sim-source".to_string(),
                format!("label=S,ppm=0,jitter_us=200,hz=1370,{fault}"),
            ];
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &[src("A", &a, &gen_exe, &sha)], &sha, &extra),
                Duration::from_secs(c.seconds + 60),
                |_| {},
            )?;
            finish(&mut a, &mut done);
            worker_checks(&r, 2, &mut checks, &mut json, &[false, lost]);
            let e = r.ended.clone().unwrap_or_default();
            sim_fault_checks(&c.sim_fault, &e, &mut checks);
            json.push(format!("\"sim_fault\":{}", json_str(&c.sim_fault)));
            let present: &[&[&str]] = if c.sim_fault == "hang" || c.sim_fault == "lost-activation" {
                &[&["A"], &[]]
            } else {
                &[&["A"], &["B"]]
            };
            let t = analyse(c, &file, present, &mut checks, &mut json);
            // a gap inside a tone (discontinuity, dropped packets, ...) has hard edges whose broadband splatter reads in every bin of its window: for
            // the faults that create gaps, the absence of foreign roles on track 1 is judged outside the windows where B dips 3 dB below its reference
            // (and their neighbours); the raw value stays in the detail
            if ["disc", "overload", "stall", "badts", "untimed", "tserr"]
                .contains(&c.sim_fault.as_str())
                && let Some((m1, Some(r1))) = t.get(1)
            {
                gap_excluded_absence(m1, *r1, &mut checks);
            }
            // track 1 legitimately has missing parts after the fault (loss, gap, hang, burst): its coverage/usable/continuity checks do not apply;
            // its accounting and the absence of every other role still do. Track 0 keeps every check.
            checks.items.retain(|i| {
                !(i.0.starts_with("track1-")
                    && (i.0.ends_with("-coverage")
                        || i.0.ends_with("usable-windows")
                        || i.0 == "track1-continuity"
                        || i.0 == "track1-B-present"))
            });
            if c.sim_fault == "overload" {
                checks.items.retain(|i| i.0 != "no-overflow");
            }
            if c.sim_fault == "lost-activation" {
                checks.items.retain(|i| i.0 != "lost-sources");
                let t0_lost = track_obj(&e, 0).and_then(|o| jnum(o, "lost_at_ms"));
                checks.add(
                    "lost-activation-sources",
                    t0_lost.is_none() && e.contains("\"lost_reason\":\"simulated"),
                    format!("track 0 lost at {t0_lost:?}; track 1 lost with a simulated reason"),
                );
            }
            // after a loss nothing of the simulated tone may come back on track 1 (windows of 100 ms; 1 s after the loss skipped)
            if lost && c.sim_fault != "lost-activation" {
                let at = t1_num(&e, "lost_at_ms");
                match t.get(1) {
                    Some((m1, Some(r1))) if at.is_finite() => {
                        let bi = role_index("B");
                        let after: Vec<_> =
                            m1.windows.iter().skip((at / 100.0) as usize + 10).collect();
                        let back = after.iter().filter(|x| x[bi] > r1 - CROSSTALK_DB).count();
                        checks.add(
                            "fault-loss-persists",
                            !after.is_empty() && back == 0,
                            format!(
                                "{back} of {} windows after the loss less than {CROSSTALK_DB} dB below the reference",
                                after.len()
                            ),
                        );
                    }
                    _ => checks.add(
                        "fault-loss-persists",
                        false,
                        "track 1 not measured or not lost".into(),
                    ),
                }
            }
        }
        "stop-one" => {
            let mut a = start_gen(&job, "A", gs, &[])?;
            let mut b = start_gen(&job, "B", gs, &[])?;
            ids.extend([a.id, b.id]);
            let srcs = [src("A", &a, &gen_exe, &sha), src("B", &b, &gen_exe, &sha)];
            let half = Duration::from_secs(c.seconds / 2);
            let mut stopped_at: Option<Duration> = None;
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &srcs, &sha, &[]),
                Duration::from_secs(c.seconds + 60),
                |t| {
                    if t >= half && stopped_at.is_none() {
                        b.stop();
                        stopped_at = Some(t);
                    }
                },
            )?;
            finish(&mut a, &mut done);
            finish(&mut b, &mut done);
            worker_checks(&r, 2, &mut checks, &mut json, &[false, true]);
            let t = analyse(c, &file, &[&["A"], &["B"]], &mut checks, &mut json);
            // track 1: B before the stop, absent at the end; the recording itself continued (track 0 present to the end)
            if let [(ta, Some(ra)), (tb, Some(rb))] = &t[..] {
                let bi = role_index("B");
                let w = &tb.windows;
                let first = w
                    .iter()
                    .take(w.len() / 4)
                    .filter(|x| x[bi] >= rb - 6.0)
                    .count();
                let last = w
                    .iter()
                    .skip(w.len() * 3 / 4)
                    .filter(|x| x[bi] > rb - CROSSTALK_DB)
                    .count();
                checks.add(
                    "b-before-stop",
                    first * 10 >= (w.len() / 4) * 9,
                    format!("{first} of {} windows of the first quarter", w.len() / 4),
                );
                checks.add("b-absent-after-stop", last == 0, format!("{last} windows of the last quarter less than {CROSSTALK_DB} dB below the reference"));
                let ai = role_index("A");
                let a_end = ta
                    .windows
                    .iter()
                    .skip(ta.windows.len() * 3 / 4)
                    .filter(|x| x[ai] >= ra - 6.0)
                    .count();
                checks.add(
                    "a-continues",
                    a_end * 10 >= (ta.windows.len() / 4) * 9,
                    format!("{a_end} windows of the last quarter"),
                );
            } else {
                checks.add(
                    "stop-one-analysis",
                    false,
                    "the tracks could not be measured".into(),
                );
            }
            json.push(format!(
                "\"b_stopped_at_ms\":{}",
                stopped_at.map_or(0, |d| d.as_millis())
            ));
        }
        "patterns" => {
            CONTINUOUS.store(false, std::sync::atomic::Ordering::Relaxed);
            let mut a = start_gen(&job, "A", gs, &["--pattern", "pause"])?;
            let mut b = start_gen(&job, "B", gs, &["--pattern", "gated"])?;
            ids.extend([a.id, b.id]);
            let srcs = [src("A", &a, &gen_exe, &sha), src("B", &b, &gen_exe, &sha)];
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &srcs, &sha, &[]),
                Duration::from_secs(c.seconds + 60),
                |_| {},
            )?;
            for g in [&mut a, &mut b] {
                finish(g, &mut done);
            }
            worker_checks(&r, 2, &mut checks, &mut json, &[false, false]);
            // on/off signals (2 s on, 2 s off): the returns of the signal are counted as well
            let t = analyse(c, &file, &[&["A"], &["B"]], &mut checks, &mut json);
            for (k, role) in [(0usize, "A"), (1, "B")] {
                if let Some((m, Some(r))) = t.get(k) {
                    let ri = role_index(role);
                    let states: Vec<bool> = m.windows.iter().map(|w| w[ri] >= r - 6.0).collect();
                    let rises = states.windows(2).filter(|p| !p[0] && p[1]).count();
                    let silent = m
                        .windows
                        .iter()
                        .filter(|w| w[ri] <= r - CROSSTALK_DB)
                        .count();
                    let expect = (c.seconds / 4).saturating_sub(1) as usize;
                    checks.add(
                        &format!("track{k}-signal-returns"),
                        rises >= expect.max(1),
                        format!("{rises} returns of the signal (>= {})", expect.max(1)),
                    );
                    checks.add(
                        &format!("track{k}-silence-present"),
                        silent * 4 >= m.windows.len(),
                        format!("{silent} of {} windows silent", m.windows.len()),
                    );
                }
            }
        }
        "repeat" => {
            let mut a = start_gen(&job, "A", 120, &[])?;
            let mut b = start_gen(&job, "B", 120, &[])?;
            ids.extend([a.id, b.id]);
            let srcs = [src("A", &a, &gen_exe, &sha), src("B", &b, &gen_exe, &sha)];
            let mut all = Vec::new();
            for k in 0..5 {
                let d = dir.join(format!("r{k}"));
                let rc = Cfg {
                    seconds: c.seconds.min(5),
                    ..clone_cfg(c)
                };
                let r = run_worker(
                    &job,
                    &worker_args(&rc, &d, &srcs, &sha, &[]),
                    Duration::from_secs(70),
                    |_| {},
                )?;
                let mut sub = Checks { items: Vec::new() };
                let mut j = Vec::new();
                worker_checks(&r, 2, &mut sub, &mut j, &[false, false]);
                analyse(
                    &rc,
                    &d.join("seg-000000.mp4"),
                    &[&["A"], &["B"]],
                    &mut sub,
                    &mut j,
                );
                checks.add(
                    &format!("repeat{k}"),
                    sub.ok(),
                    sub.items
                        .iter()
                        .filter(|i| !i.1)
                        .map(|i| i.0.clone())
                        .collect::<Vec<_>>()
                        .join(","),
                );
                all.push(format!(
                    "{{\"run\":{k},\"wall_ms\":{},\"checks\":{}}}",
                    r.wall_ms,
                    sub.json()
                ));
            }
            for g in [&mut a, &mut b] {
                finish(g, &mut done);
            }
            json.push(format!("\"repeats\":[{}]", all.join(",")));
        }
        "av"
        | "video-lost"
        | "sim-drift"
        | "sim-drift-nocorr"
        | "sim-place-smooth"
        | "sim-place-hard"
        | "sim-place-smooth-kind"
        | "sim-place-hard-kind" => {
            let n = nonce();
            let win = exe_dir().join("mf-capwin.exe");
            let wargs: Vec<String> = [
                "--nonce",
                &n,
                "--w",
                &c.w.to_string(),
                "--h",
                &c.h.to_string(),
                "--hz",
                &c.fps.to_string(),
                "--seconds",
                &gs.to_string(),
                "--pattern",
                "flash",
                "--render",
                "d3d",
            ]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
            let mut wp = spawn(&job, &win, &wargs)?;
            let ready = wait_prefix(&wp.lines, "READY", Duration::from_secs(15))
                .ok_or("the test window did not become ready")?;
            let hwnd = ready
                .split_whitespace()
                .find_map(|t| t.strip_prefix("hwnd="))
                .unwrap_or("0")
                .to_string();
            let sim = scn.starts_with("sim-drift") || scn.starts_with("sim-place");
            let mut a = start_gen(&job, "A", gs, &click)?;
            // sim-drift (Task 030): track 1 is a SIMULATED source with its own clock (c.sim_ppm), markers on QPC, the tone of role B; not a process
            let mut b = if sim {
                None
            } else {
                Some(start_gen(&job, "B", gs, &click)?)
            };
            ids.extend([wp.id, a.id]);
            let mut srcs = vec![src("A", &a, &gen_exe, &sha)];
            if let Some(b) = &b {
                ids.push(b.id);
                srcs.push(src("B", b, &gen_exe, &sha));
            }
            let mut extra: Vec<String> = [
                "--video",
                "window",
                "--win-pid",
                &wp.id.pid.to_string(),
                "--win-hwnd",
                &hwnd,
                "--win-created",
                &wp.id.start.to_string(),
                "--win-nonce",
                &n,
                "--kbps",
                "12000",
            ]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
            if sim {
                extra.extend([
                    "--sim-source".to_string(),
                    format!("label=S,ppm={},jitter_us=200,hz=1370,click=1", c.sim_ppm),
                ]);
                if scn != "sim-drift" {
                    extra.push("--no-drift-correction".into());
                }
                // Task 031: the Task 030 control keeps its hard placement (no smoothing), and so does the L-240 control
                if scn == "sim-drift-nocorr" || scn.starts_with("sim-place-hard") {
                    extra.push("--no-placement-smoothing".into());
                }
                json.push(format!("\"sim_ppm\":{}", c.sim_ppm));
            }
            // video-lost: the test window is closed in the middle of the recording (the video source is lost, the audio sources are not): the audio
            // must still end at exactly the length of the video, the frames written beyond it cut back and counted (`trimmed_frames`)
            let half = Duration::from_secs(c.seconds / 2 + 3);
            let mut closed = false;
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &srcs, &sha, &extra),
                Duration::from_secs(c.seconds + 60),
                |t| {
                    if scn == "video-lost" && t >= half && !closed {
                        let _ = wp.child.kill();
                        closed = true;
                    }
                },
            )?;
            finish(&mut a, &mut done);
            if let Some(b) = b.as_mut() {
                finish(b, &mut done);
            }
            let _ = wp.child.kill();
            if sim {
                sim_drift_checks(scn, c, &r, &mut checks);
            }
            if scn == "video-lost" {
                let video_s =
                    jnum(&r.ended.clone().unwrap_or_default(), "video_ns").unwrap_or(0.0) / 1e9;
                let trimmed = r.ended.as_deref().map_or(0, |e| {
                    e.matches("\"trimmed_frames\":").count()
                        - e.matches("\"trimmed_frames\":0,").count()
                });
                checks.add(
                    "video-lost-exercised",
                    closed && video_s > 1.0 && video_s < c.seconds as f64 - 1.0,
                    format!("window closed: {closed}; video {video_s:.3} s of {} s; {trimmed} tracks cut back", c.seconds),
                );
            }
            worker_checks(&r, 2, &mut checks, &mut json, &[false, false]);
            let t = analyse(c, &file, &[&["A"], &["B"]], &mut checks, &mut json);
            if t.len() == 2 {
                track_sync(&t[0].0, &t[1].0, &mut checks, &mut json);
            }
            if scn.starts_with("sim-place") {
                place_checks(scn, &r, &t, &mut checks, &mut json);
            }
            let flashes = analysis::flash_onsets(
                &analysis::decode_video_brightness(&c.ffmpeg, &file).unwrap_or_default(),
                f64::from(c.fps),
            );
            if let Some(o) = origin_s(&json) {
                marker_identity("video-flashes", &flashes, o, &mut checks);
            }
            if let Some((m, _)) = t.first() {
                av_report("av", m, &flashes, c, &mut checks, &mut json);
            }
            if sim && let Some((m, _)) = t.get(1) {
                av_report("av1", m, &flashes, c, &mut checks, &mut json);
                // the simulated source has no render or capture path: its markers lie on exact QPC seconds, while the markers of the real chain (the
                // generator through the audio engine, the window through WGC) arrive with that chain's constant latency (development: 28-34 ms). A
                // constant offset between them measures the test set-up, not the correction: for the simulated track only the DRIFT of these offsets
                // is judged (<= DRIFT_MS), and its ABSOLUTE position is judged on the QPC clock (sim-marker-*)
                let tracks_drift = jnum_after(&json, "\"tracks_sync\":", "drift_ms");
                let av1_drift = jnum_after(&json, "\"av1\":", "drift_ms");
                checks
                    .items
                    .retain(|i| i.0 != "tracks-sync" && i.0 != "av1-median" && i.0 != "av1-max");
                checks.add(
                    "tracks-sync-drift",
                    tracks_drift.is_some_and(|d| d.abs() <= DRIFT_MS),
                    format!("{tracks_drift:?} ms (real A vs simulated S, thirds)"),
                );
                checks.add(
                    "av1-drift-thirds",
                    av1_drift.is_some_and(|d| d.abs() <= DRIFT_MS),
                    format!("{av1_drift:?} ms (simulated S vs the picture, means of the thirds)"),
                );
                if let Some(o) = origin_s(&json) {
                    sim_marker_checks(scn, &m.clicks, o, &mut checks, &mut json);
                }
            }
        }
        "neg-not-allowed" => {
            // our own silent test window process: running, started by this driver, but NOT an authorised audio source
            let n = nonce();
            let win = exe_dir().join("mf-capwin.exe");
            let mut wp = spawn(
                &job,
                &win,
                &["--nonce".into(), n, "--seconds".into(), "20".into()],
            )?;
            ids.push(wp.id);
            let wsha = player_ffmpeg::sha256::sha256_file(&win).map_err(|e| e.to_string())?;
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &[src("W", &wp, &win, &wsha)], &sha, &[]),
                Duration::from_secs(30),
                |_| {},
            )?;
            let _ = wp.child.kill();
            expect_refusal(&r, "allow-list", &mut checks, &mut json);
        }
        "neg-wrong-created" | "neg-wrong-hash" | "neg-dead" | "neg-same-twice" => {
            let mut a = start_gen(&job, "A", if scn == "neg-dead" { 1 } else { 20 }, &[])?;
            ids.push(a.id);
            if scn == "neg-dead" {
                a.wait(Duration::from_secs(10));
            }
            let mut s = src("A", &a, &gen_exe, &sha);
            let what = match scn {
                "neg-wrong-created" => {
                    s.created += 1;
                    "creation time differs"
                }
                "neg-wrong-hash" => {
                    s.sha = "0".repeat(64);
                    "expected SHA-256"
                }
                "neg-dead" => "not running",
                _ => "two tracks",
            };
            let srcs: Vec<Src> = if scn == "neg-same-twice" {
                vec![s, src("A2", &a, &gen_exe, &sha)]
            } else {
                vec![s]
            };
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &srcs, &sha, &[]),
                Duration::from_secs(30),
                |_| {},
            )?;
            finish(&mut a, &mut done);
            expect_refusal(&r, what, &mut checks, &mut json);
        }
        "neg-uncontrolled" => {
            // the child of a generator is an authorised executable, but it was not started by the controller: refused (and it lies in A's tree)
            let mut a = start_gen(&job, "A", 20, &["--spawn-child"])?;
            ids.push(a.id);
            std::thread::sleep(Duration::from_millis(500));
            let procs = audio_capture_win::identity::snapshot()?;
            let kid = procs
                .iter()
                .find(|p| p.ppid == a.id.pid)
                .map(|p| p.pid)
                .ok_or("the child of the generator was not found")?;
            let kid_id = ProcessIdentity::of(kid).ok_or("the child ended")?;
            ids.push(kid_id);
            let s = Src {
                label: "K",
                pid: kid,
                created: kid_id.start,
                exe: gen_exe.clone(),
                sha: sha.clone(),
            };
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &[s], &sha, &[]),
                Duration::from_secs(30),
                |_| {},
            )?;
            finish(&mut a, &mut done);
            expect_refusal(&r, "controlling process", &mut checks, &mut json);
        }
        "exit-early" => {
            // the source ends about when the activation runs: either refused (explicitly) or recorded with an explicit loss - never another source
            let mut a = start_gen(&job, "A", 2, &[])?;
            let mut b = start_gen(&job, "B", gs, &[])?;
            ids.extend([a.id, b.id]);
            std::thread::sleep(Duration::from_millis(1500));
            let srcs = [src("A", &a, &gen_exe, &sha), src("B", &b, &gen_exe, &sha)];
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &srcs, &sha, &[]),
                Duration::from_secs(c.seconds + 60),
                |_| {},
            )?;
            a.wait(Duration::from_secs(5));
            finish(&mut b, &mut done);
            let e = r.ended.clone().unwrap_or_default();
            let refused = r.first.starts_with("REFUSED") || e.contains("refused");
            let lost_a = e.contains("\"lost_reason\":\"") && jnums(&e, "lost_at_ms").len() == 1;
            checks.add(
                "explicit-state",
                refused || lost_a,
                format!("refused={refused} lost={lost_a} exit {:?}", r.exit),
            );
            if !refused {
                checks.add(
                    "audio-accounted",
                    jbool(&e, "audio_accounted") == Some(true),
                    String::new(),
                );
                analyse(c, &file, &[&[], &["B"]], &mut checks, &mut json);
                checks.items.retain(|i| i.0 != "track0-A-absent");
            }
            json.push(format!(
                "\"outcome\":{}",
                json_str(if refused {
                    "refused"
                } else {
                    "recorded-with-loss"
                })
            ));
            if let Some(e) = r.ended {
                json.push(format!("\"worker\":{e}"));
            }
        }
        "fault-disk" => {
            let mut a = start_gen(&job, "A", gs, &[])?;
            ids.push(a.id);
            let extra = vec!["--audio-write-limit".to_string(), "200000".to_string()];
            let r = run_worker(
                &job,
                &worker_args(c, &dir, &[src("A", &a, &gen_exe, &sha)], &sha, &extra),
                Duration::from_secs(c.seconds + 60),
                |_| {},
            )?;
            finish(&mut a, &mut done);
            let e = r.ended.clone().unwrap_or_default();
            checks.add("fault-reported", e.contains("disk full"), String::new());
            checks.add("stop-reason", e.contains("DiskExhausted"), String::new());
            checks.add("exit-1", r.exit == Some(1), format!("{:?}", r.exit));
            checks.add(
                "ended-early",
                r.wall_ms < (c.seconds * 1000).saturating_sub(1000),
                format!("{} ms", r.wall_ms),
            );
            json.push(format!("\"worker\":{e}"));
        }
        other => return Err(format!("unknown scenario {other:?}")),
    }
    if !done.is_empty() {
        json.push(format!("\"generators\":[{}]", done.join(",")));
    }
    drop(job);
    std::thread::sleep(Duration::from_millis(300));
    let left = leftovers(&ids);
    checks.add("no-leftover-processes", left == 0, format!("{left} left"));
    let ok = checks.ok();
    Ok((
        ok,
        format!(
            "{{\"scenario\":\"{scn}\",\"verdict\":\"{}\",\"seconds\":{},\"fps\":{},\"checks\":{}{}{}}}",
            if ok { "PASS" } else { "FAIL" },
            c.seconds,
            c.fps,
            checks.json(),
            if json.is_empty() { "" } else { "," },
            json.join(",")
        ),
    ))
}

/// The A/V offsets of one track's markers against the flashes of the picture (median, maximum, drift between the thirds), checked and reported under
/// `prefix` (`av` for track 0, as in Task 029; `av1` for track 1).
fn av_report(
    prefix: &str,
    m: &analysis::TrackLevels,
    flashes: &[f64],
    c: &Cfg,
    checks: &mut Checks,
    json: &mut Vec<String>,
) {
    let off = analysis::av_offsets(&m.clicks, flashes);
    let d: Vec<f64> = off.iter().map(|p| p.1).collect();
    let med = median(&d);
    let mx = pct(&d, 1.0);
    let slope_drift = analysis::slope(&off).unwrap_or(f64::NAN)
        * (off.last().map_or(0.0, |p| p.0) - off.first().map_or(0.0, |p| p.0));
    // a flash is seen in the file only at frame resolution: each offset takes one of two values one frame apart (16.7 ms at 60 fps,
    // bimodal when the marker lies near a frame boundary), so the drift is the difference of the MEANS of the thirds (the frame
    // quantisation averages out) and is judged only with at least AV_DRIFT_MIN_PAIRS pairs (the long run); shorter runs report it
    let drift = thirds_mean_drift(&d).unwrap_or(f64::NAN);
    let third = |k: usize| {
        let n = d.len() / 3;
        median(&d[k * n..((k + 1) * n).min(d.len())])
    };
    checks.add(
        &format!("{prefix}-pairs"),
        off.len() + 2 >= flashes.len() && off.len() >= 3,
        format!(
            "{} pairs of {} flashes and {} clicks",
            off.len(),
            flashes.len(),
            m.clicks.len()
        ),
    );
    checks.add(
        &format!("{prefix}-median"),
        med.abs() <= AV_MEDIAN_MS,
        format!("{med:+.2} ms"),
    );
    checks.add(
        &format!("{prefix}-max"),
        mx <= AV_MAX_MS,
        format!("max |{mx:.2}| ms"),
    );
    if off.len() >= AV_DRIFT_MIN_PAIRS {
        checks.add(
            &format!("{prefix}-drift"),
            drift.abs() <= DRIFT_MS,
            format!(
                "{drift:+.2} ms over the run, {} pairs (least-squares {slope_drift:+.2} ms)",
                off.len()
            ),
        );
    }
    json.push(format!(
            "\"{prefix}\":{{\"pairs\":{},\"median_ms\":{med:.3},\"max_abs_ms\":{mx:.3},\"p50_abs_ms\":{:.3},\"drift_ms\":{drift:.3},\"slope_drift_ms\":{slope_drift:.3},\"start_ms\":{:.3},\"middle_ms\":{:.3},\"end_ms\":{:.3},\"frame_ms\":{:.3},\"offsets\":[{}]}}",
            off.len(),
            pct(&d, 0.5),
            third(0),
            third(1),
            third(2),
            1000.0 / f64::from(c.fps),
            d.iter().map(|v| format!("{v:.2}")).collect::<Vec<_>>().join(",")
        ));
}

/// The fault of `sim-fault` as a simulated-source spec, and whether the track must end lost.
fn sim_fault_spec(kind: &str) -> Result<(String, bool), String> {
    Ok(match kind {
        "lost-device" => ("fault=lost@4000:device-loss".into(), true),
        "lost-format" => ("fault=lost@4000:format-change".into(), true),
        "lost-capture" => ("fault=lost@4000:capture-failure".into(), true),
        // lost before the timeline exists: the loss is explicit (reason) but has no time on the timeline (`lost_at_ms` is null)
        "lost-activation" => ("fault=lost@0:activation".into(), false),
        "disc" => ("fault=disc@4000:50".into(), false),
        "badts" => ("fault=badts@4000".into(), false),
        "untimed" => ("fault=untimed@4000:20".into(), false),
        "tserr" => ("fault=tserr@4000:20".into(), false),
        "stall" => ("fault=stall@4000:300".into(), false),
        // overload: the packets pile up unread for 6 s (more than the 512-packet queue holds): the oldest are dropped, counted, and become a gap
        "overload" => ("fault=stall@4000:6000".into(), false),
        "hang" => ("fault=hang@0".into(), false),
        other => return Err(format!("unknown --sim-fault {other:?}")),
    })
}

/// The balanced JSON object (`{...}`) that follows `key` in `s`.
fn sub_obj<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let at = s.find(key)? + key.len();
    let rest = &s[at..];
    let start = rest.find('{')?;
    let (mut depth, mut in_str, mut esc) = (0i32, false, false);
    for (i, ch) in rest[start..].char_indices() {
        if in_str {
            match ch {
                _ if esc => esc = false,
                '\\' => esc = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&rest[start..start + i + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Track `i` of the worker's report, as its own JSON object.
fn track_obj(e: &str, i: usize) -> Option<&str> {
    let mut rest = &e[e.find("\"tracks\":[")? + 10..];
    for _ in 0..i {
        let o = sub_obj(rest, "")?;
        rest = &rest[rest.find(o)? + o.len()..];
    }
    sub_obj(rest, "")
}

/// A number of track 1 of the worker's report: in the track's own counters (`key`), or in one of its parts (`part.key`: feed, correction).
fn t1_num(e: &str, key: &str) -> f64 {
    let Some(t) = track_obj(e, 1) else {
        return f64::NAN;
    };
    let v = match key.split_once('.') {
        Some((part, k)) => sub_obj(t, &format!("\"{part}\":")).and_then(|o| jnum(o, k)),
        // the track's own counters come before its parts (feed, correction), so the first occurrence is the counter
        None => jnum(t, key),
    };
    v.unwrap_or(f64::NAN)
}

/// The registered outcome of each simulated fault on track 1 (read from track 1's own object of the worker's report).
fn sim_fault_checks(kind: &str, e: &str, checks: &mut Checks) {
    let t1 = |k: &str| t1_num(e, k);
    let lost1 = e.matches("\"lost_reason\":\"simulated").count();
    match kind {
        "lost-device" | "lost-format" | "lost-capture" | "lost-activation" => {
            checks.add(
                "fault-explicit-loss",
                lost1 == 1,
                format!("{lost1} tracks lost with a simulated reason"),
            );
            let (placed, at) = (t1("placed_frames"), t1("lost_at_ms"));
            if kind == "lost-activation" {
                checks.add(
                    "fault-nothing-after-loss",
                    t1("delivered_frames") == 0.0 && placed == 0.0,
                    format!("delivered {} placed {placed}", t1("delivered_frames")),
                );
            } else {
                checks.add(
                    "fault-nothing-after-loss",
                    at.is_finite() && placed <= (at + 100.0) * 48.0,
                    format!("placed {placed} frames, lost at {at} ms (limit: the loss + 100 ms)"),
                );
            }
        }
        "disc" => {
            checks.add(
                "fault-discontinuity-counted",
                t1("discontinuities") >= 1.0 && t1("gap_events") >= 1.0,
                format!(
                    "discontinuities {} gap events {}",
                    t1("discontinuities"),
                    t1("gap_events")
                ),
            );
            checks.add(
                "fault-gap-size",
                (t1("gap_silence_frames") - 2400.0).abs() <= 200.0,
                format!(
                    "{} frames of gap silence (50 ms = 2400)",
                    t1("gap_silence_frames")
                ),
            );
        }
        "badts" => checks.add(
            "fault-bad-timestamp-counted",
            t1("timestamp_errors") >= 1.0,
            format!("{}", t1("timestamp_errors")),
        ),
        "untimed" => checks.add(
            "fault-untimed-counted",
            t1("untimed_packets") >= 20.0,
            format!("{}", t1("untimed_packets")),
        ),
        "tserr" => checks.add(
            "fault-timestamp-errors-counted",
            t1("timestamp_errors") >= 20.0,
            format!("{}", t1("timestamp_errors")),
        ),
        "stall" => checks.add(
            "fault-stall-absorbed",
            t1("gap_events") == 0.0,
            format!(
                "gap events {} (a 300 ms stall is within the 500 ms hold)",
                t1("gap_events")
            ),
        ),
        "overload" => {
            checks.add(
                "fault-overflow-counted",
                t1("feed.overflow_packets") >= 1.0,
                format!(
                    "{} packets dropped by the bounded queue",
                    t1("feed.overflow_packets")
                ),
            );
            checks.add(
                "fault-overflow-gap",
                t1("gap_events") >= 1.0,
                format!("{} gap events", t1("gap_events")),
            );
        }
        "hang" => checks.add(
            "fault-hang-silence",
            t1("delivered_frames") == 0.0
                && t1("file_frames") > 0.0
                && t1("lead_silence_frames") + t1("tail_pad_frames") == t1("file_frames"),
            format!(
                "delivered {} lead {} tail {} file {}",
                t1("delivered_frames"),
                t1("lead_silence_frames"),
                t1("tail_pad_frames"),
                t1("file_frames")
            ),
        ),
        _ => checks.add("fault-known", false, kind.into()),
    }
    if !kind.starts_with("lost") {
        checks.add("fault-not-lost", lost1 == 0, String::new());
    }
}

/// Track 1 of `sim-fault`: the absence of foreign roles outside the gaps of the simulated tone B (see the scenario).
fn gap_excluded_absence(m: &TrackLevels, reference: f64, checks: &mut Checks) {
    let bi = role_index("B");
    let nw = m.windows.len();
    let mut skip = vec![false; nw];
    for k in 0..nw {
        if m.windows[k][bi] < reference - 3.0 {
            skip[k.saturating_sub(2)..(k + 3).min(nw)].fill(true);
        }
    }
    let skipped = skip.iter().filter(|x| **x).count();
    for role in ["A", "C", "K"] {
        let ri = role_index(role);
        let name = format!("track1-{role}-absent");
        let raw = checks
            .items
            .iter()
            .find(|i| i.0 == name)
            .map(|i| i.2.clone())
            .unwrap_or_default();
        checks.items.retain(|i| i.0 != name);
        let max = (0..nw)
            .filter(|k| m.usable[*k] && !skip[*k])
            .map(|k| m.windows[k][ri])
            .fold(-200.0f64, f64::max);
        checks.add(
            &format!("{name}-outside-gaps"),
            max <= reference - CROSSTALK_DB,
            format!("highest {max:.1} dBFS outside {skipped} gap windows (<= {:.1}); all windows: {raw}", reference - CROSSTALK_DB),
        );
    }
}

/// The first number `key` after `prefix` in the collected JSON fragments.
fn jnum_after(json: &[String], prefix: &str, key: &str) -> Option<f64> {
    json.iter()
        .find_map(|j| j.strip_prefix(prefix).and_then(|w| jnum(w, key)))
}

/// The absolute position of the simulated track's markers on the QPC clock (Task 030 §6): each marker's offset from its whole QPC second, in ms.
fn sim_marker_checks(
    scn: &str,
    clicks: &[f64],
    origin_s: f64,
    checks: &mut Checks,
    json: &mut Vec<String>,
) {
    let d: Vec<f64> = clicks
        .iter()
        .map(|t| {
            let q = origin_s + t;
            (q - q.round()) * 1000.0
        })
        .collect();
    if d.len() < 6 {
        checks.add("sim-markers", false, format!("only {} markers", d.len()));
        return;
    }
    let med = median(&d);
    let dev = d.iter().map(|x| (x - med).abs()).fold(0.0f64, f64::max);
    let drift = thirds_mean_drift(&d).unwrap_or(f64::NAN);
    json.push(format!(
        "\"sim_markers\":{{\"n\":{},\"median_ms\":{med:.3},\"max_dev_ms\":{dev:.3},\"drift_ms\":{drift:.3},\"offsets\":[{}]}}",
        d.len(),
        d.iter().map(|v| format!("{v:.2}")).collect::<Vec<_>>().join(",")
    ));
    if scn == "sim-drift" {
        checks.add(
            "sim-marker-phase",
            med.abs() <= SIM_PHASE_MS,
            format!("median {med:+.3} ms from the whole QPC second"),
        );
        checks.add(
            "sim-marker-spread",
            dev <= SIM_SPREAD_MS,
            format!("max {dev:.3} ms from the median"),
        );
        checks.add(
            "sim-marker-drift",
            drift.abs() <= SIM_DRIFT_MS,
            format!("{drift:+.3} ms (means of the thirds)"),
        );
    }
}

/// The registered checks of the simulated independent clock (Task 030 §6, criteria in the header).
fn sim_drift_checks(scn: &str, c: &Cfg, r: &Run, checks: &mut Checks) {
    let e = r.ended.clone().unwrap_or_default();
    let t1 = |k: &str| t1_num(&e, k);
    let video_s = jnum(&e, "video_ns").unwrap_or(0.0) / 1e9;
    let events = t1("gap_events") + t1("overlap_events");
    let net = t1("correction.removed_frames") - t1("correction.added_frames");
    let ideal = c.sim_ppm * 1e-6 * 48_000.0 * video_s;
    if scn == "sim-drift" {
        checks.add(
            "sim-correction-engaged",
            c.sim_ppm.abs() < 50.0 || t1("correction.engagements") >= 1.0,
            format!("{} engagements", t1("correction.engagements")),
        );
        if c.sim_ppm.abs() < 10.0 {
            // no drift: nothing may be resampled (the track is bit-exact placement)
            checks.add(
                "sim-zero-no-resampling",
                t1("correction.packets") == 0.0,
                format!("{} packets resampled", t1("correction.packets")),
            );
        }
        checks.add(
            "sim-placement-events",
            events <= SIM_MAX_EVENTS,
            format!("{events} gap/overlap events on the simulated track"),
        );
        if c.sim_ppm.abs() >= 50.0 {
            // every frame removed on the simulated track by any mechanism (resampler net, overlap drops, minus inserted gap silence)
            let total = net + t1("overlap_dropped_frames") - t1("gap_silence_frames");
            let tol = 0.1 * ideal.abs() + 24.0;
            let discriminates = ideal.abs() >= 2.0 * tol;
            checks.add(
                "sim-net-correction",
                discriminates && (total - ideal).abs() <= tol,
                format!(
                    "removed in total {total} frames (resampler net {net}), the clock alone {ideal:.0}, tolerance {tol:.0}{}",
                    if discriminates { "" } else { "; the run is too short to tell a correction from none at this rate" }
                ),
            );
        }
        checks.add(
            "sim-correction-bounded",
            t1("correction.max_abs_ppm") <= 1000.0 && t1("correction.clipped_samples") == 0.0,
            format!(
                "max {} ppm, {} clipped",
                t1("correction.max_abs_ppm"),
                t1("correction.clipped_samples")
            ),
        );
    } else {
        // the control: placement only - nothing resampled, the drift is corrected by counted blocks
        checks.add(
            "sim-control-no-correction",
            t1("correction.packets") == 0.0 && t1("correction.engagements") == 0.0,
            String::new(),
        );
    }
}

/// The median level of every role in one decoded channel (dBFS, absolute), as a JSON object (L-232: the level at the stage "decoded file").
fn channel_levels(x: &[f32]) -> String {
    let m = analysis::measure(x);
    let v: Vec<String> = m
        .roles
        .iter()
        .map(|(n, med, _)| format!("\"{n}\":{med:.3}"))
        .collect();
    format!("{{{}}}", v.join(","))
}

fn clone_cfg(c: &Cfg) -> Cfg {
    Cfg {
        sim_ppm: c.sim_ppm,
        sim_fault: c.sim_fault.clone(),
        ffmpeg: c.ffmpeg.clone(),
        ffprobe: c.ffprobe.clone(),
        out: c.out.clone(),
        seconds: c.seconds,
        fps: c.fps,
        encoder: c.encoder.clone(),
        w: c.w,
        h: c.h,
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(scn) = args.first().cloned() else {
        eprintln!(
            "usage: mf-audio-drive <scenario> --ffmpeg F --ffprobe P --out DIR [--seconds N]"
        );
        return ExitCode::from(2);
    };
    let num = |k: &str, d: u64| {
        arg_value(&args, k)
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let (Some(ffmpeg), Some(ffprobe), Some(out)) = (
        arg_value(&args, "--ffmpeg"),
        arg_value(&args, "--ffprobe"),
        arg_value(&args, "--out"),
    ) else {
        eprintln!("--ffmpeg, --ffprobe and --out are required");
        return ExitCode::from(2);
    };
    let seconds = num("--seconds", 10);
    // the generators run up to 20 s longer than the recording and one continuous run of a generator is authorised for at most 300 s (Task 029 §3)
    if seconds == 0 || seconds > 280 {
        eprintln!(
            "--seconds must be 1..=280 (the generators run up to 20 s longer, at most 300 s)"
        );
        return ExitCode::from(2);
    }
    let sim_ppm: f64 = arg_value(&args, "--sim-ppm")
        .and_then(|v| v.parse().ok())
        .unwrap_or(250.0);
    let ppm_limit = if scn.starts_with("sim-place") {
        3000.0
    } else {
        300.0
    };
    if sim_ppm.abs() > ppm_limit {
        eprintln!(
            "--sim-ppm must be within +-{ppm_limit} (sim-drift: beyond 300 its criteria fail by construction; sim-place-*: 3000)"
        );
        return ExitCode::from(2);
    }
    let c = Cfg {
        sim_ppm,
        sim_fault: arg_value(&args, "--sim-fault").unwrap_or_else(|| "lost-device".into()),
        ffmpeg: ffmpeg.into(),
        ffprobe: ffprobe.into(),
        out: out.into(),
        seconds,
        fps: num("--fps", 30) as u32,
        encoder: arg_value(&args, "--encoder").unwrap_or_else(|| "nvenc".into()),
        w: num("--w", 1280) as u32,
        h: num("--h", 720) as u32,
    };
    match run(&scn, &c) {
        Ok((ok, j)) => {
            println!("RESULT {j}");
            ExitCode::from(u8::from(!ok))
        }
        Err(e) => {
            println!(
                "RESULT {{\"scenario\":{},\"verdict\":\"NOT RUN\",\"error\":{}}}",
                json_str(&scn),
                json_str(&e)
            );
            ExitCode::from(2)
        }
    }
}

/// The worker's placement-event log of track 1: (kind, at frame, frames smoothed) per event.
fn placement_log(e: &str) -> Vec<(String, f64, f64)> {
    let Some(t) = track_obj(e, 1) else {
        return Vec::new();
    };
    let Some(start) = t.find("\"placement_events\":[") else {
        return Vec::new();
    };
    let mut rest = &t[start..];
    let mut out = Vec::new();
    while let Some(o) = sub_obj(rest, "") {
        if !o.contains("\"kind\":") {
            break;
        }
        let kind = o
            .split("\"kind\":\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .unwrap_or("")
            .to_string();
        out.push((
            kind,
            jnum(o, "at_frame").unwrap_or(f64::NAN),
            jnum(o, "smoothed").unwrap_or(f64::NAN),
        ));
        rest = &rest[rest.find(o).map_or(rest.len(), |p| p + o.len())..];
        if !rest.trim_start().starts_with(',') {
            break;
        }
    }
    out
}

/// Task 031 (L-240) checks of `sim-place-smooth[-kind]` / `sim-place-hard[-kind]` (criteria in the header). Track 1 holds ONLY the simulated source
/// (role B), so a foreign role in it is either splatter of B's own signal at a placement event or crosstalk of a real foreign source; the two are told
/// apart by WHERE the energy is: the windows of the worker's placement-event log (+-1 window) against all other windows. The first forms (no suffix)
/// judge every event window at CROSSTALK_DB; the `-kind` forms (registered after the first development series, as new scenarios) judge each event
/// window by the kind of event in it: a window near a gap (or a loss) at PLACE_GAP_SPLATTER_DB, a window near overlaps only at CROSSTALK_DB.
fn place_checks(
    scn: &str,
    r: &Run,
    t: &[(TrackLevels, Option<f64>)],
    checks: &mut Checks,
    json: &mut Vec<String>,
) {
    let e = r.ended.clone().unwrap_or_default();
    let t1 = |k: &str| t1_num(&e, k);
    let smooth = scn.starts_with("sim-place-smooth");
    let by_kind = scn.ends_with("-kind");
    let events = t1("gap_events") + t1("overlap_events");
    let log = placement_log(&e);
    checks.add(
        "place-events-exercised",
        events >= PLACE_MIN_EVENTS
            && t1("smoothing.events_dropped") == 0.0
            && log.len() as f64 == events,
        format!(
            "{events} placement events on track 1, {} in the log",
            log.len()
        ),
    );
    // every logged event smoothed (smooth) / none (hard), per event
    let smoothed_events = log.iter().filter(|x| x.2 > 0.0).count();
    if smooth {
        checks.add(
            "place-smoothed",
            !log.is_empty() && smoothed_events == log.len() && t1("smoothing.frames") > 0.0,
            format!(
                "{smoothed_events} of {} logged events smoothed; {} fade-outs, {} crossfades, {} fade-ins, {} frames, {} short ramps",
                log.len(),
                t1("smoothing.fade_outs"),
                t1("smoothing.crossfades"),
                t1("smoothing.fade_ins"),
                t1("smoothing.frames"),
                t1("smoothing.short")
            ),
        );
    } else {
        checks.add(
            "place-hard-unsmoothed",
            smoothed_events == 0 && t1("smoothing.frames") == 0.0,
            format!(
                "{smoothed_events} logged events smoothed, {} frames",
                t1("smoothing.frames")
            ),
        );
    }
    let Some((m, Some(reference))) = t.get(1) else {
        checks.add(
            "place-track1-measured",
            false,
            "track 1 not measured".into(),
        );
        return;
    };
    let nw = m.windows.len();
    // per window: 0 = away from events, 1 = near overlaps only, 2 = near a gap or a loss
    let mut near = vec![0u8; nw];
    let mut outside_file = 0usize;
    for (kind, at, _) in &log {
        let k = (*at / analysis::WIN as f64) as usize;
        if !at.is_finite() || *at < 0.0 || k >= nw {
            outside_file += 1;
            continue;
        }
        let v = if kind == "overlap" { 1 } else { 2 };
        for w in &mut near[k.saturating_sub(1)..(k + 2).min(nw)] {
            *w = (*w).max(v);
        }
    }
    let limit_db = |w: u8| {
        if by_kind && w == 2 {
            PLACE_GAP_SPLATTER_DB
        } else {
            CROSSTALK_DB
        }
    };
    let foreign = |k: usize| {
        ["A", "C", "K"]
            .iter()
            .map(|r| (m.windows[k][role_index(r)], *r))
            .fold((-200.0f64, ""), |a, b| if b.0 > a.0 { b } else { a })
    };
    // (windows, worst level, its window/role, worst excess over the window's own limit)
    let stat = |sel: &dyn Fn(u8) -> bool| {
        let mut s = (0usize, -200.0f64, String::new(), f64::NEG_INFINITY);
        for k in (0..nw).filter(|k| m.usable[*k] && sel(near[*k])) {
            let (v, role) = foreign(k);
            s.0 += 1;
            if v > s.1 {
                s.1 = v;
                s.2 = format!("{role} in window {k}");
            }
            s.3 = s.3.max(v - (reference - limit_db(near[k])));
        }
        s
    };
    let outside = stat(&|w| w == 0);
    let ov = stat(&|w| w == 1);
    let gp = stat(&|w| w == 2);
    let ev = stat(&|w| w > 0);
    json.push(format!(
        "\"placement\":{{\"events\":{events},\"by_kind\":{by_kind},\"events_outside_file\":{outside_file},\"overlap_windows\":{},\"overlap_worst_below_reference_db\":{:.2},\"gap_windows\":{},\"gap_worst_below_reference_db\":{:.2},\"outside_windows\":{},\"outside_worst_below_reference_db\":{:.2}}}",
        ov.0, reference - ov.1, gp.0, reference - gp.1, outside.0, reference - outside.1
    ));
    let limit = reference - CROSSTALK_DB;
    // crosstalk proper: away from every placement event no foreign role may be within 60 dB of the reference - in every form
    checks.add(
        "place-crosstalk-outside-events",
        outside.0 > 0 && outside.1 <= limit,
        format!(
            "highest {:.1} dBFS ({}) in {} windows away from events (<= {limit:.1})",
            outside.1, outside.2, outside.0
        ),
    );
    let detail = format!(
        "overlap windows {}: {:.1} dB below the reference; gap windows {}: {:.1} dB below; worst {} dB over its window's limit ({})",
        ov.0,
        reference - ov.1,
        gp.0,
        reference - gp.1,
        if ev.3.is_finite() {
            format!("{:+.1}", ev.3)
        } else {
            "n/a".into()
        },
        if by_kind {
            format!("{CROSSTALK_DB} dB near overlaps, {PLACE_GAP_SPLATTER_DB} dB near gaps")
        } else {
            format!("{CROSSTALK_DB} dB at every event window")
        }
    );
    if smooth {
        checks.add("place-splatter-at-events", ev.0 > 0 && ev.3 <= 0.0, detail);
    } else {
        // the control: the same measurement must SEE the splatter of hard cuts (else a smoothed PASS would prove nothing)
        checks.add(
            "place-control-splatter-visible",
            ev.0 > 0 && ev.3 > 0.0,
            detail,
        );
    }
    // the all-window absence checks of track 1 (Task 029): judged in the first smoothed form (as registered) and in the -kind form without gap windows;
    // otherwise reported (the event windows are judged above, the rest by place-crosstalk-outside-events - as the gap faults of sim-fault, Task 030)
    if !smooth || (by_kind && gp.0 > 0) {
        let moved: Vec<String> = checks
            .items
            .iter()
            .filter(|i| i.0.starts_with("track1-") && i.0.ends_with("-absent"))
            .map(|i| {
                format!(
                    "{{\"check\":{},\"would_pass\":{},\"detail\":{}}}",
                    json_str(&i.0),
                    i.1,
                    json_str(&i.2)
                )
            })
            .collect();
        checks
            .items
            .retain(|i| !(i.0.starts_with("track1-") && i.0.ends_with("-absent")));
        json.push(format!(
            "\"track1_absence_all_windows_reported\":[{}]",
            moved.join(",")
        ));
    }
}
