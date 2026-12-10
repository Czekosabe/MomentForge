#![forbid(unsafe_code)]
// No console: a console program gets a console host process (conhost.exe) as a CHILD, which would put a foreign executable into the captured process
// tree (found by the first process-loopback run of Task 029: the tree rule refused it). The standard handles the driver passes (pipes) still work.
#![windows_subsystem = "windows"]
//! TEST FIXTURE (Task 029): a quiet, controlled test-tone generator - the ONLY kind of process whose audio MomentForge captures in Phase 06-C.
//!
//! ```text
//! mf-audiogen --role A|B|C|K [--seconds 10] [--amp-db -30] [--pattern tone|gated|pause] [--click] [--spawn-child]
//! ```
//! * `--role`: the carrier of the role (A 500 Hz - the future game, B 1370 Hz - the future communicator, C 3110 Hz - the decoy that must never be
//!   recorded, K 830 Hz - an authorised child process). The frequencies share no low harmonics, so the analysis can tell every role apart in any track.
//! * `--amp-db`: carrier level in dBFS, clamped to -60..=-24 (quiet on purpose: the tones may be audible on the owner's speakers).
//! * `--pattern`: `tone` (continuous), `gated` (2 s carrier / 2 s digital silence, the stream keeps playing), `pause` (2 s carrier / 2 s with the
//!   render stream STOPPED - the process plays nothing - then the signal returns).
//! * `--click`: a 30 ms burst at 6 kHz (-30 dBFS; with it the tone is limited to -30 dBFS, so the sum never exceeds -24 dBFS) starting exactly at every
//!   whole second of the QPC clock EXCEPT the seconds divisible by 5 (the gaps identify the second, so a shift by whole seconds is detectable; the test window
//!   flashes at the same moments), on the MIX time of the stream (`--clock mix`, default) or its device time (`--clock device`); see the code.
//! * `--spawn-child`: starts one child `mf-audiogen --role K` (same length; ends with the parent).
//! * `--child-orphan-ms N` (with `--spawn-child`; Task 030, L-238 test of orphaned descendants): the child K starts, after N ms, ONE grandchild - our own
//!   test window `mf-capwin.exe` from the same folder (a process that is NOT on the audio allow-list, 3 s, tiny window) - and then ends at once, so the
//!   grandchild becomes an orphan of the source's tree. Only the fixed sibling file with fixed arguments; nothing else can be started.
//! * `--delay-ms N`: ready at once, but the audio starts N ms later (at most 60 s).
//!
//! Plays through the default render endpoint in shared mode (the existing `audio-win` output); it changes no volume, routing or device setting.
//! Control: one line `STOP` on stdin ends it early (end of stdin too). Output: `READY pid=.. role=.. hz=..`, then `DONE {json}`. Never started by the product.

use audio_win::WasapiOutput;
use player::engine::AudioOutput;
use std::io::{BufRead, Write};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const RATE: f64 = 48_000.0;
const CLICK_HZ: f64 = 6_000.0;
const CLICK_DBFS: f64 = -30.0;
const CLICK_MS: f64 = 30.0;

fn arg(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == key).map(|w| w[1].clone())
}

fn role_hz(role: &str) -> Option<f64> {
    match role {
        "A" => Some(500.0),
        "B" => Some(1370.0),
        "C" => Some(3110.0),
        "K" => Some(830.0),
        _ => None,
    }
}

fn qpc_100ns() -> u64 {
    // the generator is `forbid(unsafe_code)`: the QPC reading comes from the capture crate's safe wrapper
    capture_win::clock::qpc_ns() / 100
}

fn run(args: &[String]) -> Result<String, String> {
    let role = arg(args, "--role").ok_or("--role is required")?;
    let hz = role_hz(&role).ok_or("--role must be A, B, C or K")?;
    let seconds: u64 = arg(args, "--seconds").map_or(Ok(10), |v| {
        v.parse().map_err(|_| "--seconds: invalid number")
    })?;
    if seconds == 0 || seconds > 300 {
        return Err("--seconds must be 1..=300 (the authorised longest run)".into());
    }
    let amp_db: f64 = arg(args, "--amp-db").map_or(Ok(-30.0), |v| {
        v.parse().map_err(|_| "--amp-db: invalid number")
    })?;
    let click = args.iter().any(|a| a == "--click");
    // the loudest sample stays at or below -24 dBFS: tone + click, both at most -30 dBFS (independent review of Task 029)
    let amp_db = amp_db.clamp(-60.0, if click { -30.0 } else { -24.0 });
    let amp = 10f64.powf(amp_db / 20.0);
    let pattern = arg(args, "--pattern").unwrap_or_else(|| "tone".into());
    if !["tone", "gated", "pause"].contains(&pattern.as_str()) {
        return Err("--pattern must be tone, gated or pause".into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                match line {
                    Ok(l) if l.trim() == "STOP" => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            stop.store(true, Ordering::Relaxed);
        });
    }
    // `--delay-ms`: the process is ready (and verifiable) at once, but its audio starts later (a source whose signal begins after the recording);
    // checked before anything is started (independent review of Task 029: the child was started before this check)
    let delay_ms: u64 = arg(args, "--delay-ms").map_or(Ok(0), |v| {
        v.parse().map_err(|_| "--delay-ms: invalid number")
    })?;
    // the whole life of the process counts against the authorised 300 s, the delay included
    if delay_ms > 60_000 || seconds * 1000 + delay_ms > 300_000 {
        return Err("--delay-ms: at most 60 s, and --seconds plus the delay at most 300 s".into());
    }
    let orphan_ms: Option<u64> = arg(args, "--child-orphan-ms")
        .map(|v| v.parse().map_err(|_| "--child-orphan-ms: invalid number"))
        .transpose()?;
    if let Some(ms) = arg(args, "--orphan-after-ms") {
        // role K only: start the orphan-to-be after `ms`, then end at once (see the module documentation)
        let ms: u64 = ms
            .parse()
            .map_err(|_| "--orphan-after-ms: invalid number")?;
        if role != "K" || ms > 60_000 {
            return Err("--orphan-after-ms: only for the role K, at most 60 s".into());
        }
        let window = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name("mf-capwin.exe");
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            let _ = Command::new(window)
                .args(["--seconds", "3", "--hz", "10", "--w", "160", "--h", "90"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            // the parent of the grandchild ends now: the grandchild is an orphan of the tree
            std::process::exit(0);
        });
    }
    let mut child = if args.iter().any(|a| a == "--spawn-child") {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut a = vec![
            "--role".to_string(),
            "K".into(),
            "--seconds".into(),
            seconds.to_string(),
            "--amp-db".into(),
            amp_db.to_string(),
        ];
        if let Some(ms) = orphan_ms {
            a.extend(["--orphan-after-ms".to_string(), ms.to_string()]);
        }
        let c = Command::new(exe)
            .args(&a)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("the child could not start: {e}"))?;
        Some(c)
    } else {
        None
    };
    let mut out = WasapiOutput::open(None)?;
    let mut ready_printed = false;
    if delay_ms > 0 {
        ready_printed = true;
        println!(
            "READY pid={} role={role} hz={hz} delayed_ms={delay_ms}",
            std::process::id()
        );
        let _ = std::io::stdout().flush();
        let until = Instant::now() + Duration::from_millis(delay_ms);
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let buffer = out.buffer_frames();
    // keep about 60-100 ms queued: low latency for the clicks, enough margin against a late wake-up
    let (low, high) = (2_880usize.min(buffer / 2), 4_800usize.min(buffer));
    let mut written: u64 = 0;
    let mut render_clock: Vec<(u64, u64)> = Vec::new();
    let mut last_render_read: Option<Instant> = None;
    let mut volume: Option<String> = None;
    let mut block: Vec<f32> = Vec::new();
    let mut clicks_placed = 0u64;
    let (mut underruns, mut pauses) = (0u64, 0u64);
    let mut playing = false;
    let mut paused_until: Option<Instant> = None;
    let begun = Instant::now();
    let total = Duration::from_secs(seconds);
    let click_len = (CLICK_MS / 1000.0 * RATE) as u64;
    let click_amp = 10f64.powf(CLICK_DBFS / 20.0);
    // Where is stream sample 0 on the QPC clock (100 ns)? Two references:
    // * MIX time (default, `--clock mix`): the audio engine reads the stream - and process loopback captures it - at its mix passes. At a reading at
    //   QPC `t` with `w` frames written and `pad` still queued, sample `w - pad` is read at the next pass, at or after `t`: `t - (w - pad) / rate` is a
    //   lower bound of the QPC of sample 0; the highest bound of the last 2 s (a reading just before a pass) is used.
    // * DEVICE time (`--clock device`): IAudioClock (played position p at QPC q): `q - p / rate`, the lowest of the last 2 s. It includes the render
    //   latency between the mix and the device, which Task 029 found to differ between streams (two generators clicking on device time were up to 13 ms
    //   apart in the loopback capture), so it is reported (`render_latency_ms` = device - mix) but not used by default.
    let use_device_clock = arg(args, "--clock").as_deref() == Some("device");
    let mut mix_readings: std::collections::VecDeque<(Instant, f64)> =
        std::collections::VecDeque::new();
    let mut dev_readings: std::collections::VecDeque<(Instant, f64)> =
        std::collections::VecDeque::new();
    let mut clock: Option<f64> = None;
    let (mut spread_max_ms, mut n_readings) = (0.0f64, 0u64);
    let mut render_latency_ms: Option<f64> = None;
    let window = |q: &mut std::collections::VecDeque<(Instant, f64)>, now: Instant, v: f64| {
        q.push_back((now, v));
        while q
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_secs(2))
        {
            q.pop_front();
        }
    };
    while !stop.load(Ordering::Relaxed) && begun.elapsed() < total {
        let t = begun.elapsed().as_secs_f64();
        let cycle_on = (t % 4.0) < 2.0;
        if pattern == "pause" {
            if !cycle_on && playing && paused_until.is_none() {
                out.stop()?;
                playing = false;
                pauses += 1;
                paused_until = Some(Instant::now() + Duration::from_secs(2));
            }
            if let Some(u) = paused_until {
                if Instant::now() < u {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                paused_until = None;
                // the queued audio of before the pause is discarded: the signal returns fresh
                out.reset()?;
                clock = None;
                mix_readings.clear();
                dev_readings.clear();
            }
        }
        let t1 = qpc_100ns();
        let buffered = out.buffered_frames()?;
        let t2 = qpc_100ns();
        if playing && click {
            let now = Instant::now();
            window(
                &mut mix_readings,
                now,
                (t1 as f64 + t2 as f64) / 2.0 - (written - buffered as u64) as f64 * 1e7 / RATE,
            );
        }
        if playing && buffered == 0 {
            underruns += 1;
        }
        // Task 030 (L-230): the render device clock of this stream against QPC, every 500 ms (bounded) - a physical clock that IS observable
        if playing
            && render_clock.len() < 700
            && last_render_read.is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(500))
        {
            last_render_read = Some(Instant::now());
            if let Some(r) = out.device_clock().ok().filter(|(_, q)| *q != 0) {
                render_clock.push(r);
            }
        }
        if buffered >= low {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        if playing && click {
            if let Some((p, q)) = out.device_clock().ok().filter(|(_, q)| *q != 0) {
                window(
                    &mut dev_readings,
                    Instant::now(),
                    q as f64 - p as f64 * 1e7 / RATE,
                );
            }
            let dev = dev_readings.iter().map(|r| r.1).fold(f64::MAX, f64::min);
            let mix_hi = mix_readings.iter().map(|r| r.1).fold(f64::MIN, f64::max);
            let mix_lo = mix_readings.iter().map(|r| r.1).fold(f64::MAX, f64::min);
            if !mix_readings.is_empty() {
                spread_max_ms = spread_max_ms.max((mix_hi - mix_lo) / 1e4);
                n_readings += 1;
                if !dev_readings.is_empty() {
                    render_latency_ms = Some((dev - mix_hi) / 1e4);
                }
                clock = if use_device_clock {
                    (!dev_readings.is_empty()).then_some(dev)
                } else {
                    Some(mix_hi)
                };
            }
        }
        let n = high - buffered;
        block.clear();
        block.reserve(n * 2);
        let gate_on = pattern != "gated" || cycle_on;
        // QPC (100 ns) of sample `s` of the stream, when the device clock is known
        let qpc_of = |s: u64| clock.map(|zero| zero + s as f64 * 1e7 / RATE);
        for i in 0..n as u64 {
            let s = written + i;
            let mut v = if gate_on {
                amp * (2.0 * std::f64::consts::PI * hz * s as f64 / RATE).sin()
            } else {
                0.0
            };
            if click && let Some(qs) = qpc_of(s) {
                // position inside the current QPC second, in samples
                let into = (qs % 1e7) / 1e7 * RATE;
                let second = (qs / 1e7).floor() as u64;
                if !second.is_multiple_of(5) && into >= 0.0 && into < click_len as f64 {
                    v += click_amp * (2.0 * std::f64::consts::PI * CLICK_HZ * into / RATE).sin();
                    if into < 1.0 {
                        clicks_placed += 1;
                    }
                }
            }
            let v = v as f32;
            block.push(v);
            block.push(v);
        }
        out.write(&block)?;
        written += n as u64;
        if !playing {
            out.start()?;
            playing = true;
            // Task 030 (L-232): the volume of this stream and its session, READ ONLY (never set)
            if volume.is_none() {
                volume = Some(out.stream_volume().map_or_else(
                    |e| format!("{{\"error\":\"{}\"}}", e.replace(['"', '\\'], "'")),
                    |v| {
                        format!(
                            "{{\"session_master\":{:.6},\"session_muted\":{},\"stream_channels\":[{}]}}",
                            v.session_master,
                            v.session_muted,
                            v.stream_channels
                                .iter()
                                .map(|c| format!("{c:.6}"))
                                .collect::<Vec<_>>()
                                .join(",")
                        )
                    },
                ));
            }
            if !ready_printed {
                ready_printed = true;
                println!(
                    "READY pid={} role={role} hz={hz} qpc100={}",
                    std::process::id(),
                    qpc_100ns()
                );
                let _ = std::io::stdout().flush();
            }
        }
    }
    // the last queued audio plays out (at most ~100 ms), then the stream stops
    let drain_until = Instant::now() + Duration::from_millis(150);
    while Instant::now() < drain_until && out.buffered_frames().unwrap_or(0) > 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = out.stop();
    if let Some(c) = child.as_mut() {
        if let Some(mut i) = c.stdin.take() {
            let _ = writeln!(i, "STOP");
        }
        let _ = c.wait();
    }
    // render device clock against QPC: least-squares slope of (frames / 48000) over (QPC seconds), as ppm off 1
    let render_ppm = {
        let v: Vec<(f64, f64)> = render_clock
            .iter()
            .map(|(p, q)| (*q as f64 / 1e7, *p as f64 / RATE))
            .collect();
        if v.len() >= 3 {
            let (x0, y0) = v[0];
            let n = v.len() as f64;
            let (mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0);
            for (x, y) in &v {
                let (x, y) = (x - x0, y - y0);
                sx += x;
                sy += y;
                sxx += x * x;
                sxy += x * y;
            }
            let d = n * sxx - sx * sx;
            (d > 0.0).then(|| ((n * sxy - sx * sy) / d - 1.0) * 1e6)
        } else {
            None
        }
    };
    Ok(format!(
        "{{\"stream_volume\":{},\"render_clock_points\":{},\"render_clock_vs_qpc_ppm\":{},\"render_clock_span_s\":{:.3},\"role\":\"{role}\",\"hz\":{hz},\"amp_db\":{amp_db},\"pattern\":\"{pattern}\",\"frames_written\":{written},\"clicks_placed\":{clicks_placed},\"underruns\":{underruns},\"pauses\":{pauses},\"clock\":\"{}\",\"clock_readings\":{n_readings},\"clock_spread_max_ms\":{spread_max_ms:.3},\"render_latency_ms\":{},\"seconds\":{:.3}}}",
        volume.as_deref().unwrap_or("null"),
        render_clock.len(),
        render_ppm.map_or("null".into(), |v| format!("{v:.3}")),
        render_clock
            .first()
            .zip(render_clock.last())
            .map_or(0.0, |(a, b)| (b.1 as f64 - a.1 as f64) / 1e7),
        if use_device_clock { "device" } else { "mix" },
        render_latency_ms.map_or("null".into(), |v| format!("{v:.3}")),
        begun.elapsed().as_secs_f64()
    ))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(j) => {
            println!("DONE {j}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
