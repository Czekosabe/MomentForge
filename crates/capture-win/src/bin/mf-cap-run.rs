#![forbid(unsafe_code)]
//! Test driver and supervisor of Phase 06-B (Task 027). It starts OUR OWN test window (`mf-capwin`), starts the recording worker (`mf-rec-worker`) in a Job
//! Object (`KILL_ON_JOB_CLOSE`), controls it, and checks the result independently of the recorder's own counters: the file is decoded again and every
//! picture is read back (its frame number is in the picture).
//!
//! ```text
//! mf-cap-run record --ffmpeg F --ffprobe P --out DIR [--w 1280 --h 720 --fps 30 --seconds 30 --encoder nvenc --kbps 8000 --queue 8]
//!                   [--window-script "1500:minimize;3000:restore"] [--decoy] [--stop-after-ms N] [--kill-worker-at-ms N] [--grace-ms 2000]
//! mf-cap-run refuse --kind other-hwnd|other-process|bad-created|zero-created|short-nonce|dead-pid|duplicate-nonce|foreign-class|decoy-title
//!                         |no-such-candidate|monitor-candidate|game-candidate|hidden-window --ffmpeg F --out DIR
//! mf-cap-run select --select a|b --ffmpeg F --ffprobe P --out DIR [--w 1280 --h 720 --fps 30 --seconds 10 --grace-ms 2000]
//!                   [--window-script "3000:recreate"] [--respawn]      (Task 033: two test windows, the worker records the chosen one)
//! mf-cap-run inspect --file F --ffmpeg F --ffprobe P [--fps 30]      (Task 034: the picture number of every decoded frame of one recording)
//! ```
//! Output: one JSON object on stdout, and `run-report.json` next to the recording. Exit code 0 when the scenario ended as expected.

use capture_win::arg_value;
use proc_job::{Job, ProcessIdentity, spawn_in_job};
use recording_core::verify::{video_facts, video_facts_local};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

fn nonce() -> String {
    let mut s = String::new();
    for i in 0..2u8 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.write_u32(std::process::id());
        h.write_u8(i);
        s.push_str(&format!("{:012x}", h.finish() & 0xFFFF_FFFF_FFFF));
    }
    s
}

/// The test window dies with the driver on every path (an early `?` must not leave it running for minutes).
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Fixture {
    child: Child,
    lines: Receiver<String>,
    pid: u32,
    hwnd: u64,
    nonce: String,
    created: u64,
}

struct FixtureSpec<'a> {
    w: u32,
    h: u32,
    hz: u32,
    seconds: u64,
    script: &'a str,
    decoy: bool,
    /// the picture number only in cells the sparse fingerprint cannot see (`--pattern local`, L-220)
    local: bool,
    nonce: String,
    class: Option<&'a str>,
    /// `gdi` (default) or `d3d`
    render: &'a str,
    /// the window's own log of when each picture was painted/presented (Task 028)
    trace: Option<PathBuf>,
    /// position of the window (default 0,0): a window that does not cover its monitor is composed by the compositor instead of being scanned out directly
    pos: (i32, i32),
    /// added to every picture number (Task 033: the pictures of different test windows are told apart in the file)
    index_base: u32,
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

fn spawn_fixture(s: &FixtureSpec) -> Result<Fixture, String> {
    let mut cmd = Command::new(exe_dir().join("mf-capwin.exe"));
    cmd.args([
        "--nonce",
        &s.nonce,
        "--w",
        &s.w.to_string(),
        "--h",
        &s.h.to_string(),
        "--hz",
        &s.hz.to_string(),
        "--seconds",
        &s.seconds.to_string(),
        "--script",
        s.script,
    ]);
    if s.decoy {
        cmd.args(["--pattern", "decoy"]);
    }
    if s.local {
        cmd.env("MF_FIXTURE_PATTERN", "local");
    }
    if let Some(c) = s.class {
        cmd.args(["--class", c]);
    }
    if s.render != "gdi" {
        cmd.args(["--render", s.render]);
    }
    if s.pos != (0, 0) {
        cmd.args(["--x", &s.pos.0.to_string(), "--y", &s.pos.1.to_string()]);
    }
    if let Some(t) = &s.trace {
        cmd.arg("--trace").arg(t);
    }
    if s.index_base != 0 {
        cmd.args(["--index-base", &s.index_base.to_string()]);
    }
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot start mf-capwin: {e}"))?;
    let out = child.stdout.take().ok_or("no stdout")?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    let ready = wait_prefix(&rx, "READY", Duration::from_secs(15))
        .ok_or("the test window did not become ready")?;
    let get = |k: &str| {
        ready
            .split_whitespace()
            .find_map(|t| t.strip_prefix(&format!("{k}=")).map(str::to_string))
    };
    let pid: u32 = get("pid").and_then(|v| v.parse().ok()).ok_or("no pid")?;
    let hwnd: u64 = get("hwnd").and_then(|v| v.parse().ok()).ok_or("no hwnd")?;
    let created = ProcessIdentity::of(pid).map_or(0, |p| p.start);
    Ok(Fixture {
        child,
        lines: rx,
        pid,
        hwnd,
        nonce: s.nonce.clone(),
        created,
    })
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

struct Worker {
    child: Child,
    lines: Receiver<String>,
    _job: Job,
}

fn spawn_worker(args: &[String]) -> Result<Worker, String> {
    let job = Job::new_kill_on_close().map_err(|c| format!("job object: error {c}"))?;
    let mut cmd = Command::new(exe_dir().join("mf-rec-worker.exe"));
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn_in_job(&job, &mut cmd)?;
    let out = child.stdout.take().ok_or("no stdout")?;
    let err = child.stderr.take().ok_or("no stderr")?;
    let (tx, rx) = channel();
    let tx_err = tx.clone();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    // what the worker says on stderr is kept (as `ERR <line>`): it is the reason of a failure that happens before there is a report
    std::thread::spawn(move || {
        for l in BufReader::new(err).lines().map_while(Result::ok) {
            if tx_err.send(format!("ERR {l}")).is_err() {
                break;
            }
        }
    });
    Ok(Worker {
        child,
        lines: rx,
        _job: job,
    })
}

fn worker_args(a: &Args, f: &Fixture, out: &Path) -> Result<Vec<String>, String> {
    let mut v: Vec<String> = vec![
        "--ffmpeg".into(),
        a.req("--ffmpeg")?,
        "--out".into(),
        out.display().to_string(),
        "--pid".into(),
        f.pid.to_string(),
        "--hwnd".into(),
        f.hwnd.to_string(),
        "--created".into(),
        f.created.to_string(),
        "--nonce".into(),
        f.nonce.clone(),
    ];
    for k in [
        "--seconds",
        "--fps",
        "--kbps",
        "--encoder",
        "--queue",
        "--grace-ms",
    ] {
        if let Some(x) = a.get(k) {
            v.push(k.into());
            v.push(x);
        }
    }
    Ok(v)
}

/// Worker arguments for a LIST of candidates (Task 033): `--candidate` entries in the given order and the user's choice.
fn candidate_args(
    a: &Args,
    entries: &[String],
    select: u32,
    out: &Path,
) -> Result<Vec<String>, String> {
    let mut v: Vec<String> = vec![
        "--ffmpeg".into(),
        a.req("--ffmpeg")?,
        "--out".into(),
        out.display().to_string(),
        "--select".into(),
        select.to_string(),
    ];
    for e in entries {
        v.push("--candidate".into());
        v.push(e.clone());
    }
    for k in [
        "--seconds",
        "--fps",
        "--kbps",
        "--encoder",
        "--queue",
        "--grace-ms",
    ] {
        if let Some(x) = a.get(k) {
            v.push(k.into());
            v.push(x);
        }
    }
    Ok(v)
}

fn window_entry(f: &Fixture) -> String {
    format!("window:{}:{}:{}:{}", f.pid, f.hwnd, f.created, f.nonce)
}

struct Args(Vec<String>);
impl Args {
    fn get(&self, k: &str) -> Option<String> {
        arg_value(&self.0, k)
    }
    fn req(&self, k: &str) -> Result<String, String> {
        self.get(k).ok_or_else(|| format!("{k} is required"))
    }
    fn num<T: std::str::FromStr>(&self, k: &str, d: T) -> T {
        self.get(k).and_then(|v| v.parse().ok()).unwrap_or(d)
    }
    fn has(&self, k: &str) -> bool {
        self.0.iter().any(|a| a == k)
    }
}

fn json_str(s: &str) -> String {
    format!("{s:?}")
}

/// Reads the finished (or recovered) file back and describes it, independently of the recorder's counters.
fn analyse(
    a: &Args,
    file: &Path,
    fps: u32,
    window_last_index: Option<i64>,
) -> (String, Vec<Option<u32>>) {
    let (Ok(ffmpeg), Ok(ffprobe)) = (a.req("--ffmpeg"), a.req("--ffprobe")) else {
        return (
            "{\"error\":\"--ffmpeg and --ffprobe are required\"}".into(),
            vec![],
        );
    };
    let reader = if a.get("--pattern").as_deref() == Some("local") {
        video_facts_local
    } else {
        video_facts
    };
    let facts = match reader(Path::new(&ffmpeg), Path::new(&ffprobe), file) {
        Ok(f) => f,
        Err(e) => {
            return (
                format!("{{\"error\":{}}}", json_str(&e.to_string())),
                vec![],
            );
        }
    };
    let frames = facts.indices.len();
    let unreadable = facts.indices.iter().filter(|i| i.is_none()).count();
    let ids: Vec<u32> = facts.indices.iter().flatten().copied().collect();
    let (mut backwards, mut repeats, mut missing_ids, mut distinct) = (0u64, 0u64, 0u64, 0u64);
    let mut prev: Option<u32> = None;
    for &i in &ids {
        match prev {
            None => distinct += 1,
            Some(p) if i < p => backwards += 1,
            Some(p) if i == p => repeats += 1,
            Some(p) => {
                distinct += 1;
                missing_ids += u64::from(i - p - 1);
            }
        }
        prev = Some(i);
    }
    // slot 0 is the picture taken while the encoder opened; the span of the rest is what the recording really covered
    let after0: Vec<u32> = ids.iter().skip(1).copied().collect();
    // longest runs after slot 0 (read from the decoded file only): output frames repeating the previous picture, and consecutive picture numbers skipped
    let (mut longest_repeat_run, mut longest_missing_run, mut run_len) = (0u64, 0u64, 0u64);
    for w in after0.windows(2) {
        if w[1] == w[0] {
            run_len += 1;
            longest_repeat_run = longest_repeat_run.max(run_len);
        } else {
            run_len = 0;
            if w[1] > w[0] {
                longest_missing_run = longest_missing_run.max(u64::from(w[1] - w[0] - 1));
            }
        }
    }
    let (span_first, span_last) = (after0.iter().min().copied(), after0.iter().max().copied());
    let mut d0 = after0.clone();
    d0.dedup();
    let span = match (span_first, span_last) {
        (Some(f), Some(l)) => i64::from(l) - i64::from(f) + 1,
        _ => 0,
    };
    let out_of_range =
        window_last_index.map_or(0, |l| ids.iter().filter(|&&i| i64::from(i) > l).count());
    let dt = 1.0 / f64::from(fps);
    let max_dev = facts
        .pts
        .windows(2)
        .map(|w| ((w[1] - w[0]) - dt).abs())
        .fold(0.0f64, f64::max);
    let duration =
        facts.pts.last().map_or(0.0, |l| l + dt) - facts.pts.first().copied().unwrap_or(0.0);
    let probe = match media_core::probe::probe_file(
        file,
        &media_core::probe::ProbeLimits::default(),
        None,
    ) {
        Ok(m) => format!(
            "{{\"ok\":true,\"state\":\"{:?}\",\"duration_ms\":{},\"codec\":{},\"w\":{},\"h\":{},\"fps_milli\":{}}}",
            m.state(),
            m.duration_ms.map_or("null".into(), |d| d.to_string()),
            json_str(m.video.as_ref().map_or("", |v| v.codec.as_str())),
            m.video.as_ref().and_then(|v| v.width).unwrap_or(0),
            m.video.as_ref().and_then(|v| v.height).unwrap_or(0),
            m.video
                .as_ref()
                .and_then(|v| v.fps_nominal_milli)
                .unwrap_or(0),
        ),
        Err(e) => format!("{{\"ok\":false,\"error\":{}}}", json_str(&format!("{e:?}"))),
    };
    let json = format!(
        concat!(
            "{{\"codec\":{},\"width\":{},\"height\":{},\"frames\":{},\"unreadable_pictures\":{},\"distinct_ids\":{},\"repeated_pictures\":{},",
            "\"backwards\":{},\"missing_ids_between\":{},\"first_id\":{},\"slot0_id\":{},\"span_first\":{},\"span_last\":{},\"span_ids\":{},",
            "\"distinct_after_slot0\":{},\"file_longest_repeat_run\":{},\"file_longest_missing_run\":{},\"ids_beyond_window\":{},\"pts_max_deviation_ms\":{:.3},\"duration_s\":{:.3},\"media_core_probe\":{}}}"
        ),
        json_str(&facts.codec),
        facts.width,
        facts.height,
        frames,
        unreadable,
        distinct,
        repeats,
        backwards,
        missing_ids,
        ids.first().map_or("null".into(), |v| v.to_string()),
        ids.first().map_or("null".into(), |v| v.to_string()),
        span_first.map_or("null".into(), |v| v.to_string()),
        span_last.map_or("null".into(), |v| v.to_string()),
        span,
        d0.len(),
        longest_repeat_run,
        longest_missing_run,
        out_of_range,
        max_dev * 1000.0,
        duration,
        probe
    );
    (json, facts.indices)
}

fn record(a: &Args) -> Result<ExitCode, String> {
    let out = PathBuf::from(a.req("--out")?);
    let (w, h, fps, seconds) = (
        a.num("--w", 1280u32),
        a.num("--h", 720u32),
        a.num("--fps", 30u32),
        a.num("--seconds", 30u64),
    );
    let script = a.get("--window-script").unwrap_or_default();
    // Task 028: the source rate may differ from the recording rate; the window may draw by GDI (default) or by a DXGI swap chain; both leave a log
    let hz: u32 = a.num("--hz", fps);
    let render = a.get("--render").unwrap_or_else(|| "gdi".into());
    let trace_dir = a.get("--trace-dir").map(PathBuf::from);
    let pos = (a.num("--win-x", 0i32), a.num("--win-y", 0i32));
    if let Some(d) = &trace_dir {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    // the window lives longer than the recording, so that "window gone" is never confused with "recording over"
    let main_fixture = spawn_fixture(&FixtureSpec {
        w,
        h,
        hz,
        seconds: seconds + 12,
        script: &script,
        decoy: false,
        local: a.get("--pattern").as_deref() == Some("local"),
        nonce: nonce(),
        class: None,
        render: &render,
        trace: trace_dir.as_ref().map(|d| d.join("fixture.csv")),
        pos,
        index_base: 0,
    })?;
    let mut decoy = None;
    if a.has("--decoy") {
        decoy = Some(spawn_fixture(&FixtureSpec {
            w,
            h,
            hz: fps,
            seconds: seconds + 12,
            script: "",
            decoy: true,
            local: false,
            nonce: nonce(),
            class: None,
            render: "gdi",
            trace: None,
            pos: (0, 0),
            index_base: 0,
        })?);
    }
    let decoy_above = decoy
        .as_ref()
        .map(|d| capture_win::identity::is_above(d.hwnd, main_fixture.hwnd));
    let mut fx = main_fixture;
    if let Some(ms) = a
        .get("--worker-delay-ms")
        .and_then(|v| v.parse::<u64>().ok())
    {
        std::thread::sleep(Duration::from_millis(ms));
    }
    let mut wargs = worker_args(a, &fx, &out)?;
    if let Some(d) = &trace_dir {
        wargs.push("--trace".into());
        wargs.push(d.join("worker.csv").display().to_string());
    }
    let mut worker = spawn_worker(&wargs)?;
    let worker_pid = worker.child.id();
    let t0 = Instant::now();
    let (stop_at, kill_at): (Option<u64>, Option<u64>) = (
        a.get("--stop-after-ms").and_then(|v| v.parse().ok()),
        a.get("--kill-worker-at-ms").and_then(|v| v.parse().ok()),
    );
    let (mut stopped, mut killed) = (false, false);
    let limit = Duration::from_secs(seconds + 120);
    let exit = loop {
        if let Some(s) = worker.child.try_wait().map_err(|e| e.to_string())? {
            break s.code();
        }
        let el = t0.elapsed();
        if !stopped && stop_at.is_some_and(|ms| el >= Duration::from_millis(ms)) {
            stopped = true;
            if let Some(stdin) = worker.child.stdin.as_mut() {
                let _ = stdin.write_all(b"STOP\n");
                let _ = stdin.flush();
            }
        }
        if !killed && kill_at.is_some_and(|ms| el >= Duration::from_millis(ms)) {
            killed = true;
            let _ = worker.child.kill(); // a hard kill, like a crash: nothing is finalised
        }
        if el > limit {
            let _ = worker.child.kill();
            let _ = worker.child.wait();
            return Err("the worker did not end within the time limit".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let wall_ms = t0.elapsed().as_millis();
    let mut ended: Option<String> = None;
    let mut started: Option<String> = None;
    let mut refused_line: Option<String> = None;
    let mut worker_error: Option<String> = None;
    while let Ok(l) = worker.lines.try_recv() {
        if let Some(j) = l.strip_prefix("ENDED ") {
            ended = Some(j.to_string());
        } else if l.starts_with("STARTED") {
            started = Some(l);
        } else if l.starts_with("REFUSED") {
            refused_line = Some(l);
        } else if let Some(e) = l.strip_prefix("ERR ") {
            worker_error = Some(e.chars().take(300).collect());
        }
    }
    // the worker and its encoder helper are gone before the file is read (a hard-killed worker must not leave a helper still finalising it)
    drop(worker);
    let done = wait_prefix(&fx.lines, "DONE", Duration::from_secs(seconds + 30));
    let window_json = done
        .as_deref()
        .and_then(|d| d.strip_prefix("DONE "))
        .unwrap_or("null")
        .to_string();
    let last_index: Option<i64> = window_json
        .split("\"last_index\":")
        .nth(1)
        .and_then(|r| r.split([',', '}']).next())
        .and_then(|v| v.parse().ok());
    let _ = fx.child.kill();
    let _ = fx.child.wait();
    if let Some(mut d) = decoy.take() {
        let _ = d.child.kill();
        let _ = d.child.wait();
    }
    let final_path = out.join("seg-000000.mp4");
    let (file_json, file_ids) = if final_path.exists() {
        analyse(a, &final_path, fps, last_index)
    } else {
        ("null".to_string(), vec![])
    };
    // Task 028: the per-picture accounting (window log + worker trace + the numbers read from the decoded file)
    let trace_json = match &trace_dir {
        None => "null".to_string(),
        Some(d) => {
            let ids_csv: String = file_ids
                .iter()
                .enumerate()
                .map(|(k, i)| format!("{k},{}\n", i.map_or(-1, i64::from)))
                .collect();
            let _ = std::fs::write(d.join("file-ids.csv"), ids_csv);
            let fx_text = std::fs::read_to_string(d.join("fixture.csv")).unwrap_or_default();
            match std::fs::read_to_string(d.join("worker.csv"))
                .map_err(|e| e.to_string())
                .and_then(|t| capture_win::trace_report::parse_worker(&t))
            {
                Ok(wk) => {
                    let fxt = capture_win::trace_report::parse_fixture(&fx_text);
                    let j = capture_win::trace_report::report(&fxt, &wk, &file_ids, fps);
                    // the path from the slot clock to the encoder's input (Task 028 round 2): appended as one more field of the trace report
                    let j = match j.strip_suffix('}') {
                        Some(head) => format!(
                            "{head},\"encoder_input\":{}}}",
                            capture_win::trace_report::encoder_input_report(&wk)
                        ),
                        None => j,
                    };
                    let _ = std::fs::write(d.join("trace-report.json"), &j);
                    j
                }
                Err(e) => format!("{{\"error\":{}}}", json_str(&e)),
            }
        }
    };
    let report = format!(
        "{{\"scenario\":\"record\",\"hz\":{hz},\"render\":{},\"trace\":{trace_json},\"w\":{w},\"h\":{h},\"fps\":{fps},\"seconds\":{seconds},\"worker_pid\":{worker_pid},\"worker_exit\":{},\"killed\":{killed},\"stopped\":{stopped},\"decoy_above_main\":{},\"wall_ms\":{wall_ms},\"started\":{},\"refused\":{},\"worker_error\":{},\"worker\":{},\"window\":{},\"file\":{}}}",
        json_str(&render),
        exit.map_or("null".to_string(), |c| c.to_string()),
        decoy_above.map_or("null".to_string(), |b| b.to_string()),
        started.as_deref().map_or("null".to_string(), json_str),
        refused_line.as_deref().map_or("null".to_string(), json_str),
        worker_error.as_deref().map_or("null".to_string(), json_str),
        ended.as_deref().unwrap_or("null"),
        window_json,
        file_json
    );
    if out.exists() {
        let _ = std::fs::write(out.join("run-report.json"), &report);
    }
    println!("{report}");
    Ok(ExitCode::from(u8::from(exit != Some(0) && !killed)))
}

/// Many short recordings of ONE window, one worker process per recording (the isolation rule: a capture session leaves a handle behind for the life of
/// its process, so every session gets a fresh process). Every file is read back.
fn cycles(a: &Args) -> Result<ExitCode, String> {
    let out = PathBuf::from(a.req("--out")?);
    let n: u32 = a.num("--cycles", 25);
    let (w, h, fps, seconds) = (
        a.num("--w", 1280u32),
        a.num("--h", 720u32),
        a.num("--fps", 30u32),
        a.num("--seconds", 2u64),
    );
    let life = (u64::from(n) * (seconds + 8) + 20).min(400);
    let mut fx = spawn_fixture(&FixtureSpec {
        w,
        h,
        hz: fps,
        seconds: life,
        script: "",
        decoy: false,
        local: false,
        nonce: nonce(),
        class: None,
        render: "gdi",
        trace: None,
        pos: (0, 0),
        index_base: 0,
    })?;
    let (mut ok, mut rows) = (0u32, Vec::new());
    let t_all = Instant::now();
    for i in 0..n {
        let dir = out.join(format!("cycle-{i:03}"));
        let mut worker = spawn_worker(&worker_args(a, &fx, &dir)?)?;
        let t0 = Instant::now();
        let exit = loop {
            if let Some(s) = worker.child.try_wait().map_err(|e| e.to_string())? {
                break s.code();
            }
            if t0.elapsed() > Duration::from_secs(seconds + 60) {
                let _ = worker.child.kill();
                let _ = worker.child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut ended = None;
        while let Ok(l) = worker.lines.try_recv() {
            if let Some(j) = l.strip_prefix("ENDED ") {
                ended = Some(j.to_string());
            }
        }
        let file = dir.join("seg-000000.mp4");
        let analysis = if file.exists() {
            analyse(a, &file, fps, None).0
        } else {
            "null".to_string()
        };
        let good = exit == Some(0) && ended.is_some() && file.exists();
        ok += u32::from(good);
        rows.push(format!(
            "{{\"i\":{i},\"exit\":{},\"wall_ms\":{},\"worker\":{},\"file\":{analysis}}}",
            exit.map_or("null".to_string(), |c| c.to_string()),
            t0.elapsed().as_millis(),
            ended.as_deref().unwrap_or("null")
        ));
    }
    let _ = fx.child.kill();
    let _ = fx.child.wait();
    let report = format!(
        "{{\"scenario\":\"cycles\",\"cycles\":{n},\"ok\":{ok},\"wall_ms\":{},\"rows\":[{}]}}",
        t_all.elapsed().as_millis(),
        rows.join(",")
    );
    if out.exists() {
        let _ = std::fs::write(out.join("run-report.json"), &report);
    }
    println!("{report}");
    Ok(ExitCode::from(u8::from(ok != n)))
}

/// The picture-number ranges of the windows of the `select` scenario (the top byte of the number names the window instance).
const BASE_A: u32 = 0x1000_0000;
const BASE_B: u32 = 0x2000_0000;
const BASE_RESPAWN: u32 = 0x3000_0000;
/// What `recreate` adds to the range of a window that re-created itself.
const RECREATED: u32 = 0x0100_0000;

/// Task 033: two of OUR test windows with different picture-number ranges, on the same place of the screen (the one NOT chosen is created last, so it
/// covers the chosen one). The worker gets the list of both and the user's choice, and goes through the common source model (selection, grant, start).
/// Every picture of the decoded file is attributed to a window instance by its number; the chosen window may close, re-create itself (same process, new
/// handle) or be replaced by a new process with the same title (`--respawn`): none of them may appear in the file.
fn select(a: &Args) -> Result<ExitCode, String> {
    let out = PathBuf::from(a.req("--out")?);
    let (w, h, fps, seconds) = (
        a.num("--w", 1280u32),
        a.num("--h", 720u32),
        a.num("--fps", 30u32),
        a.num("--seconds", 10u64),
    );
    let pick = a.get("--select").unwrap_or_else(|| "a".into());
    let (chosen_base, other_base, chosen_id) = match pick.as_str() {
        "a" => (BASE_A, BASE_B, 0u32),
        "b" => (BASE_B, BASE_A, 1u32),
        other => return Err(format!("--select must be a or b, not {other:?}")),
    };
    let script = a.get("--window-script").unwrap_or_default();
    let respawn = a.has("--respawn");
    let start = |script: &str, base: u32, nonce: String| {
        spawn_fixture(&FixtureSpec {
            w,
            h,
            hz: fps,
            seconds: seconds + 12,
            script,
            decoy: false,
            local: false,
            nonce,
            class: None,
            render: "gdi",
            trace: None,
            pos: (0, 0),
            index_base: base,
        })
    };
    // the chosen window first, the other one last: the other one is above it (the capture of a window does not depend on what covers it)
    let mut chosen = start(&script, chosen_base, nonce())?;
    let mut other = start("", other_base, nonce())?;
    let other_above = capture_win::identity::is_above(other.hwnd, chosen.hwnd);
    let rect_json = |h: u64| {
        capture_win::identity::window_rect(h).map_or("null".to_string(), |(l, t, r, b)| {
            format!("[{l},{t},{r},{b}]")
        })
    };
    let (rect_chosen, rect_other) = (rect_json(chosen.hwnd), rect_json(other.hwnd));
    let (fa, fb) = if chosen_id == 0 {
        (&chosen, &other)
    } else {
        (&other, &chosen)
    };
    let entries = [window_entry(fa), window_entry(fb)];
    let (pa, ha, pb, hb) = (fa.pid, fa.hwnd, fb.pid, fb.hwnd);
    let mut worker = spawn_worker(&candidate_args(a, &entries, chosen_id, &out)?)?;
    let t0 = Instant::now();
    let mut replacement: Option<Fixture> = None;
    // when the replacement window was ready (ms after the worker started): it must be alive while the worker still waits for its source
    let mut replacement_ready_ms: Option<u128> = None;
    let limit = Duration::from_secs(seconds + 60);
    let exit = loop {
        if let Some(s) = worker.child.try_wait().map_err(|e| e.to_string())? {
            break s.code();
        }
        // the chosen window's process ended (script `close`): start a NEW process with the same title (same nonce) at the same place
        if respawn
            && replacement.is_none()
            && chosen
                .child
                .try_wait()
                .map_err(|e| e.to_string())?
                .is_some()
        {
            replacement = Some(start("", BASE_RESPAWN, chosen.nonce.clone())?);
            replacement_ready_ms = Some(t0.elapsed().as_millis());
        }
        if t0.elapsed() > limit {
            let _ = worker.child.kill();
            let _ = worker.child.wait();
            return Err("the worker did not end within the time limit".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let wall_ms = t0.elapsed().as_millis();
    let (mut ended, mut source, mut refused_line, mut worker_error) = (None, None, None, None);
    let mut lines = Vec::new();
    while let Ok(l) = worker.lines.try_recv() {
        if let Some(j) = l.strip_prefix("ENDED ") {
            ended = Some(j.to_string());
        } else if let Some(j) = l.strip_prefix("SOURCE ") {
            source = Some(j.to_string());
        } else if l.starts_with("REFUSED") {
            refused_line = Some(l.clone());
        } else if let Some(e) = l.strip_prefix("ERR ") {
            worker_error = Some(e.chars().take(300).collect::<String>());
        }
        if l.starts_with("CANDIDATE") || l.starts_with("SELECTED") || l.starts_with("AUTHORIZED") {
            lines.push(json_str(&l));
        }
    }
    drop(worker);
    // the z-order at the end (both windows still exist in the runs without close): the other window still covers the chosen one
    let other_above_end = capture_win::identity::is_above(other.hwnd, chosen.hwnd);
    let mut recreated = None;
    while let Ok(l) = chosen.lines.try_recv() {
        if let Some(v) = l.strip_prefix("RECREATED hwnd=") {
            recreated = v.trim().parse::<u64>().ok();
        }
    }
    let replacement_info = replacement.as_ref().map(|r| (r.pid, r.hwnd));
    for f in [Some(&mut chosen), Some(&mut other), replacement.as_mut()]
        .into_iter()
        .flatten()
    {
        let _ = f.child.kill();
        let _ = f.child.wait();
    }
    let final_path = out.join("seg-000000.mp4");
    let (file_json, ids) = if final_path.exists() {
        analyse(a, &final_path, fps, None)
    } else {
        ("null".to_string(), vec![])
    };
    // attribution of every output picture to a window instance by its number range
    let in_range = |i: u32, base: u32| i >= base && i < base + RECREATED;
    let mut n = [0u64; 7]; // chosen, other, chosen re-created, other re-created, replacement process, anything else, unreadable
    for i in &ids {
        let k = match *i {
            None => 6,
            Some(v) if in_range(v, chosen_base) => 0,
            Some(v) if in_range(v, other_base) => 1,
            Some(v) if in_range(v, chosen_base + RECREATED) => 2,
            Some(v) if in_range(v, other_base + RECREATED) => 3,
            Some(v) if in_range(v, BASE_RESPAWN) => 4,
            Some(_) => 5,
        };
        n[k] += 1;
    }
    let report = format!(
        concat!(
            "{{\"scenario\":\"select\",\"select\":{},\"w\":{},\"h\":{},\"fps\":{},\"seconds\":{},\"window_script\":{},\"respawn\":{},",
            "\"windows\":{{\"a\":{{\"pid\":{},\"hwnd\":{},\"base\":{}}},\"b\":{{\"pid\":{},\"hwnd\":{},\"base\":{}}},",
            "\"other_above_chosen\":{},\"other_above_chosen_end\":{},\"rect_chosen\":{},\"rect_other\":{},\"recreated_hwnd\":{},\"replacement\":{},\"replacement_ready_ms\":{}}},",
            "\"worker_exit\":{},\"wall_ms\":{},\"worker_lines\":[{}],\"refused\":{},\"worker_error\":{},",
            "\"attribution\":{{\"frames\":{},\"chosen\":{},\"other\":{},\"chosen_recreated\":{},\"other_recreated\":{},\"replacement\":{},\"foreign_number\":{},\"unreadable\":{}}},",
            "\"source\":{},\"worker\":{},\"file\":{}}}"
        ),
        json_str(&pick),
        w,
        h,
        fps,
        seconds,
        json_str(&script),
        respawn,
        pa,
        ha,
        if chosen_id == 0 {
            chosen_base
        } else {
            other_base
        },
        pb,
        hb,
        if chosen_id == 0 {
            other_base
        } else {
            chosen_base
        },
        other_above,
        other_above_end,
        rect_chosen,
        rect_other,
        recreated.map_or("null".to_string(), |v| v.to_string()),
        replacement_info.map_or("null".to_string(), |(p, h)| format!(
            "{{\"pid\":{p},\"hwnd\":{h}}}"
        )),
        replacement_ready_ms.map_or("null".to_string(), |v| v.to_string()),
        exit.map_or("null".to_string(), |c| c.to_string()),
        wall_ms,
        lines.join(","),
        refused_line.as_deref().map_or("null".to_string(), json_str),
        worker_error.as_deref().map_or("null".to_string(), json_str),
        ids.len(),
        n[0],
        n[1],
        n[2],
        n[3],
        n[4],
        n[5],
        n[6],
        source.as_deref().unwrap_or("null"),
        ended.as_deref().unwrap_or("null"),
        file_json
    );
    if out.exists() {
        let _ = std::fs::write(out.join("run-report.json"), &report);
    }
    println!("{report}");
    // the driver only checks that the scenario ran; the verdict is the measurement script's (it knows which outcome each scenario expects)
    Ok(ExitCode::from(u8::from(
        ended.is_none() && refused_line.is_none(),
    )))
}

/// Starts the worker with a tampered target and expects a refusal that creates nothing.
fn refuse(a: &Args) -> Result<ExitCode, String> {
    let kind = a.req("--kind")?;
    let out = PathBuf::from(a.req("--out")?);
    let mk = |n: String, secs: u64| {
        spawn_fixture(&FixtureSpec {
            w: 640,
            h: 360,
            hz: 30,
            seconds: secs,
            script: "",
            decoy: false,
            local: false,
            nonce: n,
            class: None,
            render: "gdi",
            trace: None,
            pos: (0, 0),
            index_base: 0,
        })
    };
    let mut a_fx = mk(nonce(), 20)?;
    let mut extra: Option<Fixture> = None;
    let mut args = worker_args(a, &a_fx, &out)?;
    let set = |args: &mut Vec<String>, k: &str, v: String| {
        if let Some(i) = args.iter().position(|x| x == k) {
            args[i + 1] = v;
        }
    };
    match kind.as_str() {
        "other-hwnd" => {
            let b = mk(nonce(), 20)?;
            set(&mut args, "--hwnd", b.hwnd.to_string());
            extra = Some(b);
        }
        "other-process" => {
            let b = mk(nonce(), 20)?;
            set(&mut args, "--pid", b.pid.to_string());
            set(&mut args, "--created", b.created.to_string());
            set(&mut args, "--hwnd", b.hwnd.to_string());
            extra = Some(b);
        }
        "bad-created" => set(&mut args, "--created", (a_fx.created + 1).to_string()),
        "zero-created" => set(&mut args, "--created", "0".into()),
        "short-nonce" => set(&mut args, "--nonce", "abc".into()),
        "duplicate-nonce" => {
            let b = mk(a_fx.nonce.clone(), 20)?;
            // Task 034: the uniqueness scan reads only windows of the target and of declared own processes - the second test process is declared
            args.push("--peer".into());
            args.push(format!("{}:{}", b.pid, b.created));
            extra = Some(b);
        }
        // a window of ANOTHER class whose title is exactly the test window title: the class check alone must refuse it
        "foreign-class" => {
            let b = spawn_fixture(&FixtureSpec {
                w: 640,
                h: 360,
                hz: 30,
                seconds: 20,
                script: "",
                decoy: false,
                local: false,
                nonce: nonce(),
                class: Some("MfForeignClass"),
                render: "gdi",
                trace: None,
                pos: (0, 0),
                index_base: 0,
            })?;
            set(&mut args, "--pid", b.pid.to_string());
            set(&mut args, "--created", b.created.to_string());
            set(&mut args, "--hwnd", b.hwnd.to_string());
            set(&mut args, "--nonce", b.nonce.clone());
            extra = Some(b);
        }
        // a window that carries the nonce in its title but is not the test window (the decoy has another title): the exact-title check must refuse it
        "decoy-title" => {
            let b = spawn_fixture(&FixtureSpec {
                w: 640,
                h: 360,
                hz: 30,
                seconds: 20,
                script: "",
                decoy: true,
                local: false,
                nonce: nonce(),
                class: None,
                render: "gdi",
                trace: None,
                pos: (0, 0),
                index_base: 0,
            })?;
            set(&mut args, "--pid", b.pid.to_string());
            set(&mut args, "--created", b.created.to_string());
            set(&mut args, "--hwnd", b.hwnd.to_string());
            set(&mut args, "--nonce", b.nonce.clone());
            extra = Some(b);
        }
        "dead-pid" => {
            let _ = a_fx.child.kill();
            let _ = a_fx.child.wait();
        }
        // Task 033, the common source model: an entry that is not in the list; a stand-in monitor and a stand-in game (refused by the policy, nothing
        // is enumerated or captured); a window that cannot show anything (minimised) is not selectable
        "no-such-candidate" => args = candidate_args(a, &[window_entry(&a_fx)], 7, &out)?,
        "monitor-candidate" => {
            args = candidate_args(
                a,
                &[window_entry(&a_fx), "monitor:STAND-IN-MONITOR:77:0".into()],
                1,
                &out,
            )?;
        }
        "game-candidate" => {
            let e = window_entry(&a_fx).replacen("window:", "game:", 1) + ":standin-game.exe";
            args = candidate_args(a, &[e], 0, &out)?;
        }
        "hidden-window" => {
            let b = spawn_fixture(&FixtureSpec {
                w: 640,
                h: 360,
                hz: 30,
                seconds: 20,
                script: "0:minimize",
                decoy: false,
                local: false,
                nonce: nonce(),
                class: None,
                render: "gdi",
                trace: None,
                pos: (0, 0),
                index_base: 0,
            })?;
            args = candidate_args(a, &[window_entry(&a_fx), window_entry(&b)], 1, &out)?;
            extra = Some(b);
        }
        other => return Err(format!("unknown kind {other:?}")),
    }
    let mut worker = spawn_worker(&args)?;
    let t0 = Instant::now();
    let exit = loop {
        if let Some(s) = worker.child.try_wait().map_err(|e| e.to_string())? {
            break s.code();
        }
        if t0.elapsed() > Duration::from_secs(30) {
            let _ = worker.child.kill();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut refused = None;
    while let Ok(l) = worker.lines.try_recv() {
        if l.starts_with("REFUSED") {
            refused = Some(l);
        }
    }
    let created_something = out.exists();
    let _ = a_fx.child.kill();
    let _ = a_fx.child.wait();
    if let Some(mut b) = extra {
        let _ = b.child.kill();
        let _ = b.child.wait();
    }
    // the refusal must come from the rule under test, not from any other failure of the worker
    let expected = match kind.as_str() {
        "other-hwnd" => "does not belong to the declared process",
        "other-process" => "exact title",
        "bad-created" => "different time",
        "zero-created" => "identity is partial",
        "short-nonce" => "nonce must be",
        "duplicate-nonce" => "carry the nonce",
        "dead-pid" => "is not running",
        "foreign-class" => "window class",
        "decoy-title" => "exact title",
        "no-such-candidate" => "no candidate 7",
        "monitor-candidate" => "Phase 06-H",
        "game-candidate" => "D-149",
        "hidden-window" => "not visible",
        _ => "",
    };
    let reason_ok =
        !expected.is_empty() && refused.as_deref().is_some_and(|r| r.contains(expected));
    let ok = exit == Some(3) && reason_ok && !created_something;
    println!(
        "{{\"scenario\":\"refuse\",\"kind\":{},\"expected\":{},\"reason_ok\":{reason_ok},\"exit\":{},\"refused\":{},\"created_something\":{created_something},\"ok\":{ok}}}",
        json_str(&kind),
        json_str(expected),
        exit.map_or("null".to_string(), |c| c.to_string()),
        refused.as_deref().map_or("null".to_string(), json_str)
    );
    Ok(ExitCode::from(u8::from(!ok)))
}

/// Task 034: decodes one finished recording and prints the analysis and the picture number of every decoded frame (`null` = unreadable), so that a
/// recording made through the window picker can be checked frame by frame.
fn inspect(a: &Args) -> Result<ExitCode, String> {
    let file = PathBuf::from(a.req("--file")?);
    let fps = a.num("--fps", 30u32);
    let (json, idx) = analyse(a, &file, fps, None);
    let ids: Vec<String> = idx
        .iter()
        .map(|i| i.map_or("null".into(), |v| v.to_string()))
        .collect();
    println!("{{\"analysis\":{json},\"indices\":[{}]}}", ids.join(","));
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let all: Vec<String> = std::env::args().skip(1).collect();
    let Some(mode) = all.first().cloned() else {
        eprintln!("usage: mf-cap-run record|refuse ...");
        return ExitCode::from(2);
    };
    let a = Args(all);
    let r = match mode.as_str() {
        "record" => record(&a),
        "refuse" => refuse(&a),
        "cycles" => cycles(&a),
        "select" => select(&a),
        "inspect" => inspect(&a),
        _ => Err("unknown mode".into()),
    };
    match r {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
