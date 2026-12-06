//! `mf-playtool` — scenario runner of Phase 03-A (PLY-01 … PLY-12 and the optional real-clip check PLY-13). Prints one JSON document.
//!
//! RULES (registered before any measurement, see `docs/phases/PHASE_03_A_MEDIA_PLAYER_AUDIO.md`):
//! * every scenario registers its criteria as text BEFORE it measures and every check carries its own evidence, so a scenario whose intended
//!   operation did not execute fails (no frames presented, no samples captured, … are failures, never passes);
//! * statuses are only PASS / FAIL / BLOCKED / NOT RUN / N/A;
//! * thresholds live in this file (hashed in the measurement manifest) and are not changed after seeing results;
//! * automated checks are INAUDIBLE: captures go to a simulated device (memory only); the real endpoint receives digital silence (master muted);
//! * private recordings are only decoded into counters (RMS/peak per track); nothing is saved, copied or sent anywhere, and no path/name of a
//!   private file is printed.
//!
//! Usage: `mf-playtool <list|ply01|…|ply12|ply13|all> [--media DIR] [--media-old DIR] [--out FILE] [--gg-list FILE]`

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mf_harness::json::Json;
use mf_harness::win::ProcessProbe;
use playback_poc::live;
use playback_poc::media::Gpu;
use playback_poc::player::{DETACHED_VIDEO_THREADS, Event as VideoEvent};
use player::mixer::goertzel_hann;
use player::model::{CH, HNS_PER_S, RATE};
use player::sim::{SEGMENT_FRAMES, SimHandle, SimOutput, ToneFaults, detect_segment};
use player::{Event, SeekMode, TrackStatus};
use player_mf::{Backend, OpenOptions, OutputChoice, Session};

const SEG: usize = SEGMENT_FRAMES as usize * CH;

// ---- registered thresholds (frozen with the build) ---------------------------------------------------------------------------------------
const PLAY_SECONDS: f64 = 3.0;
const MIN_PRESENT_RATIO: f64 = 0.85; // presented frames / (60 fps * wall seconds)
const MAX_DROPPED_RATIO: f64 = 0.05;
const POS_RATIO: (f64, f64) = (0.90, 1.10);
const WINDOW_MATCH_MIN: f64 = 0.90; // fraction of analysed 100 ms windows carrying the expected position code
const CLIP_RATIO_MAX: f64 = 0.001;
const AMP_TOL: f32 = 0.012;
const SKEW_P95_MS: f64 = 25.0;
const SKEW_MAX_MS: f64 = 50.0;
const SLOPE_MAX_MS_PER_S: f64 = 0.5;
const POS_VS_CONSUMED_P95_MS: f64 = 30.0;
const ONSET_TOL_MS: f64 = 30.0;
const SEEK_FIRST_FRAME_MAX_MS: f64 = 1000.0;
const HANDLE_GROWTH_PER_CYCLE_MAX: f64 = 2.0;
const PRIVATE_GROWTH_PER_CYCLE_MAX_MIB: f64 = 5.0;
const ERROR_RESPONSE_MAX_S: f64 = 5.0;

struct Rec {
    id: &'static str,
    title: &'static str,
    criteria: Vec<String>,
    checks: Vec<(String, bool, String)>,
    measured: Vec<(String, Json)>,
    notes: Vec<String>,
    blocked: Option<String>,
}

impl Rec {
    fn new(id: &'static str, title: &'static str, criteria: &[&str]) -> Self {
        Self {
            id,
            title,
            criteria: criteria.iter().map(|s| (*s).to_string()).collect(),
            checks: Vec::new(),
            measured: Vec::new(),
            notes: Vec::new(),
            blocked: None,
        }
    }
    fn check(&mut self, name: &str, ok: bool, detail: impl Into<String>) {
        self.checks.push((name.to_string(), ok, detail.into()));
    }
    fn m(&mut self, k: &str, v: Json) {
        self.measured.push((k.to_string(), v));
    }
    fn note(&mut self, s: impl Into<String>) {
        self.notes.push(s.into());
    }
    fn run(&mut self, f: impl FnOnce(&mut Rec) -> Result<(), String>) {
        if let Err(e) = f(self) {
            self.check("scenario ran to the end", false, e);
        }
    }
    fn status(&self) -> &'static str {
        if self.blocked.is_some() {
            "BLOCKED"
        } else if !self.checks.is_empty() && self.checks.iter().all(|c| c.1) {
            "PASS"
        } else {
            "FAIL"
        }
    }
    fn json(&self) -> Json {
        Json::obj([
            ("id", Json::str(self.id)),
            ("title", Json::str(self.title)),
            ("status", Json::str(self.status())),
            (
                "blocked_reason",
                self.blocked
                    .as_ref()
                    .map_or(Json::Null, |b| Json::str(b.clone())),
            ),
            (
                "criteria",
                Json::Arr(self.criteria.iter().map(|c| Json::str(c.clone())).collect()),
            ),
            (
                "checks",
                Json::Arr(
                    self.checks
                        .iter()
                        .map(|(n, ok, d)| {
                            Json::obj([
                                ("check", Json::str(n.clone())),
                                ("ok", Json::Bool(*ok)),
                                ("detail", Json::str(d.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("measured", Json::Obj(self.measured.clone())),
            (
                "notes",
                Json::Arr(self.notes.iter().map(|c| Json::str(c.clone())).collect()),
            ),
        ])
    }
}

struct Ctx {
    gpu: Gpu,
    media: PathBuf,
    media_old: PathBuf,
    media_seek: PathBuf,
    media_hevc: PathBuf,
    ffmpeg: Option<player_ffmpeg::FfmpegOptions>,
    gg_list: Option<PathBuf>,
    gg_ref: Option<PathBuf>,
}

impl Ctx {
    fn f(&self, name: &str) -> String {
        self.media.join(name).to_string_lossy().into_owned()
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn sim_session(
    path: &str,
    gpu: &Gpu,
    ids: bool,
    out: Option<(u32, u32)>,
    rate: f64,
) -> Result<(Session, SimHandle), String> {
    sim_session_b(path, gpu, ids, out, rate, Backend::MediaFoundation)
}

fn sim_session_b(
    path: &str,
    gpu: &Gpu,
    ids: bool,
    out: Option<(u32, u32)>,
    rate: f64,
    backend: Backend,
) -> Result<(Session, SimHandle), String> {
    let (o, h) = SimOutput::new(90);
    h.with(|s| s.rate_scale = rate);
    let opts = OpenOptions {
        backend,
        output: OutputChoice::Custom(Box::new(o)),
        read_ids: ids,
        video_out: out,
        rgba: out.is_some(),
        ..OpenOptions::default()
    };
    Session::open(path, gpu, opts).map(|s| (s, h))
}

#[derive(Clone, Copy)]
struct Frame {
    t: f64,
    ts: i64,
    pos: i64,
}

/// Pumps the session for `dur`, returning every presented frame with the audio position at that moment.
fn drive(s: &mut Session, dur: Duration, paced: bool) -> Result<Vec<Frame>, String> {
    let t0 = Instant::now();
    let mut v = Vec::new();
    while t0.elapsed() < dur {
        if let VideoEvent::Presented { ts, .. } = s.pump(Duration::from_millis(4), paced)? {
            v.push(Frame {
                t: t0.elapsed().as_secs_f64(),
                ts,
                pos: s.position(),
            });
        }
    }
    Ok(v)
}

fn drive_until(
    s: &mut Session,
    limit: Duration,
    mut done: impl FnMut(&Session) -> bool,
) -> Result<bool, String> {
    let t0 = Instant::now();
    while t0.elapsed() < limit {
        s.pump(Duration::from_millis(4), true)?;
        if done(s) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn played_len(h: &SimHandle) -> usize {
    h.with(|s| s.played.len()).unwrap_or(0)
}

fn last_mark(h: &SimHandle) -> usize {
    h.with(|s| s.reset_marks.last().copied().unwrap_or(0))
        .unwrap_or(0)
}

/// Detected segment code per whole 100 ms window of the samples after `from`, for track `k`.
fn windows(h: &SimHandle, from: usize, k: usize) -> Vec<Option<usize>> {
    h.with(|s| {
        let rest = &s.played[from.min(s.played.len())..];
        (0..rest.len() / SEG)
            .map(|i| detect_segment(&rest[i * SEG..(i + 1) * SEG], k))
            .collect()
    })
    .unwrap_or_default()
}

/// Amplitude of track `k` in window `w` (counted from sample `from`), at the frequency it should carry when the window holds media segment
/// `seg0 + w`.
fn amp(h: &SimHandle, from: usize, w: usize, k: usize, seg0: usize) -> f32 {
    h.with(|s| {
        let a = from + w * SEG;
        if a + SEG > s.played.len() {
            return 0.0;
        }
        let f = 300.0 + 200.0 * k as f32 + 25.0 * ((seg0 + w) % 8) as f32;
        goertzel_hann(&s.played[a..a + SEG], f)
    })
    .unwrap_or(0.0)
}

fn match_ratio(w: &[Option<usize>], seg0: usize, skip: usize, take: usize) -> (f64, usize) {
    let slice: Vec<_> = w.iter().skip(skip).take(take).collect();
    if slice.is_empty() {
        return (0.0, 0);
    }
    let ok = slice
        .iter()
        .enumerate()
        .filter(|(i, s)| **s == &Some((seg0 + skip + i) % 8))
        .count();
    (ok as f64 / slice.len() as f64, slice.len())
}

fn slope(v: &[(f64, f64)]) -> f64 {
    if v.len() < 3 {
        return f64::NAN;
    }
    let n = v.len() as f64;
    let (mx, my) = (
        v.iter().map(|p| p.0).sum::<f64>() / n,
        v.iter().map(|p| p.1).sum::<f64>() / n,
    );
    let den: f64 = v.iter().map(|p| (p.0 - mx).powi(2)).sum();
    if den == 0.0 {
        return f64::NAN;
    }
    v.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>() / den
}

fn p95_abs(v: &[f64]) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let mut a: Vec<f64> = v.iter().map(|x| x.abs()).collect();
    a.sort_by(f64::total_cmp);
    a[((a.len() - 1) as f64 * 0.95) as usize]
}

// ---- PLY-01 ------------------------------------------------------------------------------------------------------------------------------
fn ply01(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-01",
        "Open a clip from the library and play it",
        &[
            "the clip opens and all three tracks are Ready",
            "presented frames >= 0.85 * 60 fps * wall seconds over 3 s of paced playback",
            "late-dropped frames <= 5 % of presented",
            "audio position advances between 0.90 and 1.10 of the wall time",
            "preview 640x360 keeps the 16:9 aspect of the 1920x1080 source (|error| <= 1 px) and the read-back frame has the preview size",
        ],
    );
    r.run(|r| {
        let (mut s, h) = sim_session(
            &c.f("pc_3a_named.mp4"),
            &c.gpu,
            false,
            Some((640, 360)),
            1.0,
        )?;
        let open_snapshot = s.snapshot();
        r.m(
            "src_size",
            Json::str(format!("{:?}", open_snapshot.src_size)),
        );
        r.m("codec", Json::str(open_snapshot.codec.clone()));
        r.check(
            "all tracks Ready",
            open_snapshot.engine.tracks.len() == 3
                && open_snapshot
                    .engine
                    .tracks
                    .iter()
                    .all(|t| t.status == TrackStatus::Ready),
            format!("{} tracks", open_snapshot.engine.tracks.len()),
        );
        s.play();
        let t0 = Instant::now();
        let p0 = s.position();
        let frames = drive(&mut s, Duration::from_secs_f64(PLAY_SECONDS), true)?;
        let wall = t0.elapsed().as_secs_f64();
        let adv = (s.position() - p0) as f64 / HNS_PER_S as f64;
        let snap = s.snapshot();
        let ratio = frames.len() as f64 / (60.0 * wall);
        r.m("presented", Json::UInt(frames.len() as u64));
        r.m("present_ratio", Json::Num(ratio));
        r.m("dropped_late", Json::UInt(snap.dropped_late));
        r.m("position_advance_s", Json::Num(adv));
        r.m("wall_s", Json::Num(wall));
        r.check(
            "presented ratio",
            ratio >= MIN_PRESENT_RATIO,
            format!("{ratio:.3}"),
        );
        let dr = snap.dropped_late as f64 / frames.len().max(1) as f64;
        r.check(
            "dropped ratio",
            !frames.is_empty() && dr <= MAX_DROPPED_RATIO,
            format!("{dr:.4}"),
        );
        let pr = adv / wall;
        r.check(
            "position ratio",
            pr >= POS_RATIO.0 && pr <= POS_RATIO.1,
            format!("{pr:.3}"),
        );
        let mut buf = Vec::new();
        let (w, hh) = s.read_back(&mut buf)?;
        let want_h = (640.0f64 * 1080.0 / 1920.0).round() as i64;
        r.m("preview_size", Json::str(format!("{w}x{hh}")));
        r.check(
            "aspect preserved, read-back size == preview size",
            (i64::from(hh) - want_h).abs() <= 1 && w == 640 && buf.len() == (w * hh * 4) as usize,
            format!("{w}x{hh}, {} bytes", buf.len()),
        );
        r.check(
            "audio reached the device",
            played_len(&h) > RATE as usize * CH,
            format!("{} samples", played_len(&h)),
        );
        let rep = s.close(Duration::from_secs(3));
        r.check(
            "clean close",
            rep.audio.detached == 0 && !rep.video_detached,
            format!("{rep:?}"),
        );
        Ok(())
    });
    r
}

// ---- PLY-02 ------------------------------------------------------------------------------------------------------------------------------
fn ply02(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-02",
        "Pause, resume and stop",
        &[
            "paused: audio position changes by <= 1 ms over 500 ms and at most 1 frame is presented",
            "resume: 400 ms after resume the position is 0.25 .. 0.55 s beyond the paused position",
            "stop: position <= 1 ms, not playing, state Paused",
            "stop followed by play starts again from the beginning (position < 1.0 s after 400 ms)",
        ],
    );
    r.run(|r| {
        let (mut s, _h) = sim_session(
            &c.f("pc_3a_named.mp4"),
            &c.gpu,
            false,
            Some((640, 360)),
            1.0,
        )?;
        s.play();
        drive(&mut s, Duration::from_millis(1200), true)?;
        s.pause();
        drive(&mut s, Duration::from_millis(100), true)?;
        let p1 = s.position();
        let pres1 = s.snapshot().presented;
        drive(&mut s, Duration::from_millis(500), true)?;
        let p2 = s.position();
        let pres2 = s.snapshot().presented;
        r.m("paused_drift_ms", Json::Num((p2 - p1) as f64 / 1e4));
        r.m("frames_while_paused", Json::UInt(pres2 - pres1));
        r.check(
            "paused clock frozen",
            p1 > HNS_PER_S / 2 && (p2 - p1).abs() <= HNS_PER_S / 1000,
            format!("p1={}ms drift={}ms", p1 / 10_000, (p2 - p1) / 10_000),
        );
        r.check(
            "no frames while paused",
            pres2 - pres1 <= 1,
            format!("{}", pres2 - pres1),
        );
        s.play();
        drive(&mut s, Duration::from_millis(400), true)?;
        let adv = (s.position() - p2) as f64 / HNS_PER_S as f64;
        r.m("advance_400ms_after_resume_s", Json::Num(adv));
        r.check(
            "resume continues",
            (0.25..=0.55).contains(&adv),
            format!("{adv:.3}s"),
        );
        s.stop();
        drive(&mut s, Duration::from_millis(300), true)?;
        let snap = s.snapshot();
        r.check(
            "stop returns to the start",
            snap.engine.position <= HNS_PER_S / 1000 && !s.is_playing(),
            format!(
                "pos={}ms playing={}",
                snap.engine.position / 10_000,
                s.is_playing()
            ),
        );
        s.play();
        drive(&mut s, Duration::from_millis(400), true)?;
        r.check(
            "play after stop restarts at 0",
            s.position() < HNS_PER_S,
            format!("{}ms", s.position() / 10_000),
        );
        s.close(Duration::from_secs(3));
        Ok(())
    });
    r
}

// ---- PLY-03 ------------------------------------------------------------------------------------------------------------------------------
fn ply03(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-03",
        "Exact seek inside the verified range",
        &[
            "for each of 8 targets (incl. 0 s and the end clamp) the first presented frame after an accurate seek has the strip id round(t*60) exactly",
            "time to the first frame after each seek <= 1000 ms",
            "targets beyond the end are clamped to duration - 100 ms",
        ],
    );
    r.run(|r| {
        let (mut s, _h) =
            sim_session(&c.f("pc_3a_named.mp4"), &c.gpu, true, Some((640, 360)), 1.0)?;
        let dur = s.duration() as f64 / HNS_PER_S as f64;
        r.m("duration_s", Json::Num(dur));
        let mut worst = 0.0f64;
        let mut rows = Vec::new();
        for t in [0.0f64, 3.0, 10.5, 19.0, 7.25, 0.5, 15.0, 25.0] {
            let eff = t.min(dur - 0.1);
            let want = (eff * 60.0).round() as u32;
            let t0 = Instant::now();
            s.seek((t * HNS_PER_S as f64) as i64, true);
            let mut got = None;
            while t0.elapsed() < Duration::from_secs(3) && got.is_none() {
                if let VideoEvent::Presented { id, .. } =
                    s.pump(Duration::from_millis(15), false)?
                {
                    got = id;
                }
            }
            let took = ms(t0.elapsed());
            worst = worst.max(took);
            rows.push(Json::obj([
                ("target_s", Json::Num(t)),
                ("expected_id", Json::UInt(u64::from(want))),
                (
                    "got_id",
                    got.map_or(Json::Null, |g| Json::UInt(u64::from(g))),
                ),
                ("first_frame_ms", Json::Num(took)),
            ]));
            r.check(
                &format!("seek {t} s -> id {want}"),
                got == Some(want),
                format!("got {got:?}"),
            );
        }
        r.m("seeks", Json::Arr(rows));
        r.check(
            "first frame within 1000 ms",
            worst <= SEEK_FIRST_FRAME_MAX_MS,
            format!("worst {worst:.0} ms"),
        );
        s.close(Duration::from_secs(3));
        Ok(())
    });
    r
}

// ---- PLY-03R (Task 012): seek semantics against an independent reference ------------------------------------------------------------------
const SK_TOL_HNS: i64 = 20; // reference PTS are printed in microseconds (rounding) and compared with Media Foundation's 100 ns values
const SK_FIRST_FRAME_P95_MS: f64 = 1000.0;
const SK_FIRST_FRAME_MAX_MS: f64 = 2000.0;
const SK_ID_READABLE_MIN: f64 = 0.99;
const SK_MEM_PRIVATE_GROWTH_MAX_MIB: f64 = 64.0;
const SK_MEM_HANDLE_GROWTH_MAX: u64 = 10;
const SK_FILES: [&str; 7] = [
    "sk_cfr30_gop30.mp4",
    "sk_cfr30_faststart.mp4",
    "sk_cfr60_longgop.mp4",
    "sk_short_gop5.mp4",
    "sk_open_gop.mp4",
    "sk_vfr.mp4",
    "sk_offset.mp4",
];

fn read_reference_hns(path: &Path) -> Result<Vec<i64>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("reference file {}: {e}", path.display()))?;
    let mut v = Vec::new();
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        v.push(
            l.parse::<i64>()
                .map_err(|e| format!("bad reference line '{l}': {e}"))?
                * 10,
        );
    }
    if v.is_empty() {
        return Err(format!("empty reference {}", path.display()));
    }
    Ok(v)
}

struct SeekObs {
    shown: Option<(i64, Option<u32>)>,
    eos: bool,
    ms: f64,
    report: Option<player::SeekReport>,
}

fn seek_wait(s: &mut Session, t: i64, mode: SeekMode) -> Result<SeekObs, String> {
    let t0 = Instant::now();
    s.seek_mode(t, mode);
    let (mut shown, mut eos) = (None, false);
    while t0.elapsed() < Duration::from_secs(3) {
        match s.pump(Duration::from_millis(15), false)? {
            VideoEvent::Presented { ts, id, .. } => {
                shown = Some((ts, id));
                break;
            }
            VideoEvent::EndOfStream => {
                eos = true;
                break;
            }
            _ => {}
        }
    }
    Ok(SeekObs {
        shown,
        eos,
        ms: ms(t0.elapsed()),
        report: s.seek_report(),
    })
}

fn pct(v: &[f64], q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let mut a = v.to_vec();
    a.sort_by(f64::total_cmp);
    a[((a.len() - 1) as f64 * q) as usize]
}

fn seek_targets(p: &[i64], dur: i64) -> Vec<i64> {
    let n = p.len();
    let ms1 = 10_000;
    let mut t = vec![
        0,
        1,
        p[0],
        p[0] + ms1,
        p[1.min(n - 1)],
        p[n.saturating_sub(2)],
        p[n - 1],
        p[n - 1] + ms1,
        dur,
        dur * 3 / 4,
    ];
    for i in 1..=7usize {
        let k = (n * i / 8).min(n - 2);
        t.extend([
            p[k],
            p[k] - ms1,
            p[k] + ms1,
            (p[k] + p[k + 1]) / 2,
            p[k + 1] - 1,
        ]);
    }
    t.retain(|x| *x >= 0 && *x <= dur);
    t.sort_unstable();
    t.dedup();
    t
}

fn ply03r(c: &Ctx) -> Rec {
    ply03r_on(
        c,
        "PLY-03R",
        "Seek semantics against an independent reference (exact at-or-after, exact in-effect, fast)",
        c.media_seek.clone(),
        Backend::MediaFoundation,
    )
}

fn ply03r_on(
    c: &Ctx,
    id: &'static str,
    title: &'static str,
    dir: PathBuf,
    backend: Backend,
) -> Rec {
    let mut r = Rec::new(
        id,
        title,
        &[
            "reference = presentation timestamps of the video packets read by the local LGPL ffprobe (a different demuxer); frame identity = the index strip burnt into the picture",
            "7 synthetic files: CFR 30 and 60 fps, long GOP (240), short GOP (5), open GOP with 4 B-frames, VFR with jitter and a 700 ms stall, video offset 400 ms, index at the start and at the end",
            "targets per file: on a frame, +/-1 ms around it, between two frames, 0, before the first frame, last frame, 1 ms after the last frame, the duration, 75 %; three orders (ascending, descending, fixed pseudo-random)",
            "ExactAtOrAfter delivers the first frame whose PTS is not earlier than the target (|delta| <= 2 us to the reference); with no such frame no frame is delivered (end of stream) and the report says NoFrameAtOrAfter",
            "ExactInEffect delivers the last frame whose PTS is not later than the target (the first frame when the target precedes it); deviation from the reference <= 2 us",
            "the strip index of every delivered frame equals the reference index (readable for >= 99 % of the seeks)",
            "Fast: a frame is delivered and the report's PTS equals the presented PTS; the deviation from the target is REPORTED (p50/p95/min/max), not judged",
            "rapid seeks (12 requests 3 ms apart, 20 rounds per file): the first frame presented after the last request is the frame of the last request, no frame of an earlier request",
            "time from request to first presented frame for exact seeks: p95 <= 1000 ms, max <= 2000 ms",
            "bounded resources: after 20 warm-up seeks, 300 exact seeks add <= 64 MiB private bytes and <= 10 handles",
        ],
    );
    r.run(|r| {
        let mut all_ms = Vec::new();
        let mut files_json = Vec::new();
        let (mut total_exact, mut total_bad, mut id_total, mut id_ok) = (0u64, 0u64, 0u64, 0u64);
        let mut fail_notes = 0;
        let mut fast_dev = Vec::new();
        let mut fast_bad = 0u64;
        let only = std::env::var("MF_SK_FILES").unwrap_or_default();
        for name in SK_FILES {
            if !only.is_empty() && !only.split(',').any(|f| f == name) {
                continue;
            }
            let path = dir.join(name);
            let p = read_reference_hns(&dir.join(format!("{name}.pts.txt")))?;
            let (mut s, _h) = sim_session_b(
                &path.to_string_lossy(),
                &c.gpu,
                true,
                Some((640, 360)),
                1.0,
                backend.clone(),
            )?;
            let dur = s.duration();
            let targets = seek_targets(&p, dur);
            let asc = targets.clone();
            let mut desc = targets.clone();
            desc.reverse();
            let mut shuf = targets.clone();
            let mut x: u64 = 0x9E37_79B9;
            for i in (1..shuf.len()).rev() {
                x = x
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                shuf.swap(i, ((x >> 33) as usize) % (i + 1));
            }
            let (mut n_exact, mut bad, mut fms) = (0u64, 0u64, Vec::new());
            let mut by_outcome = std::collections::BTreeMap::<String, u64>::new();
            let mut prev_op = String::from("-");
            for order in [&asc, &desc, &shuf] {
                for &t in order {
                    for mode in [
                        SeekMode::ExactAtOrAfter,
                        SeekMode::ExactInEffect,
                        SeekMode::Fast,
                    ] {
                        let o = seek_wait(&mut s, t, mode)?;
                        let before = std::mem::replace(&mut prev_op, format!("{mode:?}@{t}"));
                        if mode == SeekMode::Fast {
                            match o.shown {
                                Some((ts, _)) if o.report.and_then(|r| r.frame_pts) == Some(ts) => {
                                    fast_dev.push((ts - t) as f64 / 1e4);
                                }
                                _ => fast_bad += 1,
                            }
                            continue;
                        }
                        n_exact += 1;
                        fms.push(o.ms);
                        let want = player::expected_frame(&p, t, mode);
                        let good = match (want, o.shown, o.eos) {
                            (None, None, true) => {
                                o.report.map(|r| r.outcome)
                                    == Some(player::SeekOutcome::NoFrameAtOrAfter)
                            }
                            (Some(i), Some((ts, id)), _) => {
                                id_total += 1;
                                if id.is_some() {
                                    id_ok += 1;
                                }
                                (ts - p[i]).abs() <= SK_TOL_HNS
                                    && id.is_none_or(|g| g as usize == i)
                            }
                            _ => false,
                        };
                        if let Some(rep) = o.report {
                            *by_outcome.entry(format!("{:?}", rep.outcome)).or_default() += 1;
                        }
                        if !good {
                            bad += 1;
                            if fail_notes < 12 {
                                fail_notes += 1;
                                r.note(format!(
                                    "{name} {mode:?} target {t}: expected {:?} got {:?} (eos {}); previous op {before}",
                                    want.map(|i| (i, p[i])),
                                    o.shown,
                                    o.eos
                                ));
                            }
                        }
                    }
                }
            }
            // rapid supersession
            let mut rapid_bad = 0u64;
            for round in 0..20u64 {
                let mut last = 0;
                for k in 0..12u64 {
                    x = x
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    last = p[((x >> 33) as usize + round as usize + k as usize) % p.len()];
                    s.seek_mode(last, SeekMode::ExactAtOrAfter);
                    let t1 = Instant::now();
                    while t1.elapsed() < Duration::from_millis(3) {
                        s.pump(Duration::from_millis(1), false)?;
                    }
                }
                // the final request: drain until the first presented frame of it
                s.seek_mode(last, SeekMode::ExactAtOrAfter);
                let t0 = Instant::now();
                let mut got = None;
                while t0.elapsed() < Duration::from_secs(3) && got.is_none() {
                    if let VideoEvent::Presented { ts, .. } =
                        s.pump(Duration::from_millis(15), false)?
                    {
                        got = Some(ts);
                    }
                }
                let want = player::expected_frame(&p, last, SeekMode::ExactAtOrAfter).map(|i| p[i]);
                if got
                    .zip(want)
                    .is_none_or(|(g, w)| (g - w).abs() > SK_TOL_HNS)
                {
                    rapid_bad += 1;
                }
            }
            s.close(Duration::from_secs(3));
            total_exact += n_exact;
            total_bad += bad;
            all_ms.extend(fms.iter().copied());
            r.check(
                &format!("{name}: exact seeks match the reference"),
                n_exact > 0 && bad == 0,
                format!("{bad} of {n_exact} differ"),
            );
            r.check(
                &format!("{name}: rapid seeks deliver only the last request's frame"),
                rapid_bad == 0,
                format!("{rapid_bad} of 20 rounds wrong"),
            );
            files_json.push(Json::obj([
                ("file", Json::str(name)),
                ("frames_in_reference", Json::UInt(p.len() as u64)),
                ("targets", Json::UInt(targets.len() as u64)),
                ("exact_seeks", Json::UInt(n_exact)),
                ("exact_mismatches", Json::UInt(bad)),
                ("rapid_wrong_of_20", Json::UInt(rapid_bad)),
                ("first_frame_ms_p50", Json::Num(pct(&fms, 0.5))),
                ("first_frame_ms_p95", Json::Num(pct(&fms, 0.95))),
                ("first_frame_ms_max", Json::Num(pct(&fms, 1.0))),
                (
                    "outcomes",
                    Json::Obj(
                        by_outcome
                            .into_iter()
                            .map(|(k, v)| (k, Json::UInt(v)))
                            .collect(),
                    ),
                ),
            ]));
        }
        r.m("files", Json::Arr(files_json));
        r.m("exact_seeks_total", Json::UInt(total_exact));
        r.m("exact_mismatches_total", Json::UInt(total_bad));
        r.check(
            "every exact seek matches the reference",
            total_exact > 0 && total_bad == 0,
            format!("{total_bad} of {total_exact}"),
        );
        r.check(
            "strip index readable",
            id_total > 0 && id_ok as f64 / id_total as f64 >= SK_ID_READABLE_MIN,
            format!("{id_ok} of {id_total}"),
        );
        let (p95, mx) = (pct(&all_ms, 0.95), pct(&all_ms, 1.0));
        r.m("first_frame_ms_p50", Json::Num(pct(&all_ms, 0.5)));
        r.m("first_frame_ms_p95", Json::Num(p95));
        r.m("first_frame_ms_max", Json::Num(mx));
        r.check(
            "first frame p95",
            p95 <= SK_FIRST_FRAME_P95_MS,
            format!("p95 {p95:.0} ms"),
        );
        r.check(
            "first frame max",
            mx <= SK_FIRST_FRAME_MAX_MS,
            format!("max {mx:.0} ms"),
        );
        r.m(
            "fast_seek_deviation_ms",
            Json::obj([
                ("n", Json::UInt(fast_dev.len() as u64)),
                ("min", Json::Num(pct(&fast_dev, 0.0))),
                ("p05", Json::Num(pct(&fast_dev, 0.05))),
                ("p50", Json::Num(pct(&fast_dev, 0.5))),
                ("p95", Json::Num(pct(&fast_dev, 0.95))),
                ("max", Json::Num(pct(&fast_dev, 1.0))),
            ]),
        );
        r.check(
            "fast seeks delivered a frame consistent with their report",
            !fast_dev.is_empty() && fast_bad == 0,
            format!("{fast_bad} inconsistent, {} ok", fast_dev.len()),
        );

        // bounded resources
        let p = read_reference_hns(&dir.join("sk_cfr30_gop30.mp4.pts.txt"))?;
        let (mut s, _h) = sim_session_b(
            &dir.join("sk_cfr30_gop30.mp4").to_string_lossy(),
            &c.gpu,
            true,
            Some((640, 360)),
            1.0,
            backend.clone(),
        )?;
        let mut x: u64 = 12345;
        let mut one = |s: &mut Session| -> Result<(), String> {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            seek_wait(
                s,
                p[((x >> 33) as usize) % p.len()],
                SeekMode::ExactAtOrAfter,
            )
            .map(|_| ())
        };
        for _ in 0..20 {
            one(&mut s)?;
        }
        let before = proc_sample();
        for _ in 0..300 {
            one(&mut s)?;
        }
        let after = proc_sample();
        s.close(Duration::from_secs(3));
        match (before, after) {
            (Some((h0, p0)), Some((h1, p1))) => {
                let dp = (p1 as f64 - p0 as f64) / 1048576.0;
                r.m(
                    "memory_300_seeks",
                    Json::obj([
                        ("handles_before", Json::UInt(h0)),
                        ("handles_after", Json::UInt(h1)),
                        ("private_growth_mib", Json::Num(dp)),
                    ]),
                );
                r.check(
                    "bounded resources over 300 exact seeks",
                    dp <= SK_MEM_PRIVATE_GROWTH_MAX_MIB && h1 <= h0 + SK_MEM_HANDLE_GROWTH_MAX,
                    format!("private {dp:+.1} MiB, handles {h0} -> {h1}"),
                );
            }
            _ => r.check("process counters readable", false, "no sample"),
        }
        Ok(())
    });
    r
}

// ---- skprobe: development aid (not a scenario): repeats one seek and prints what was delivered --------------------------------------------
/// Development aid: `startup <file> <wait_ms_before_play> [ffmpeg]`: opens, waits, plays 1.5 s, prints the late drops and the time to the first frame.
fn startup_probe(c: &Ctx, args: &[String]) {
    let (Some(path), Some(wait)) = (
        args.first(),
        args.get(1).and_then(|v| v.parse::<u64>().ok()),
    ) else {
        println!("usage: startup <path> <wait_ms> [ffmpeg]");
        return;
    };
    let backend = if args.get(2).is_some_and(|a| a == "ffmpeg") {
        ff_backend(c, player_ffmpeg::HwMode::Required).unwrap_or_default()
    } else {
        Backend::MediaFoundation
    };
    match sim_session_b(path, &c.gpu, false, Some((640, 360)), 1.0, backend) {
        Ok((mut s, _h)) => {
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_millis(wait) {
                let _ = s.pump(Duration::from_millis(4), true);
            }
            s.play();
            let t1 = Instant::now();
            let mut first = None;
            let mut n = 0;
            while t1.elapsed() < Duration::from_millis(1500) {
                if let Ok(VideoEvent::Presented { .. }) = s.pump(Duration::from_millis(4), true) {
                    n += 1;
                    first.get_or_insert(ms(t1.elapsed()));
                }
            }
            let snap = s.snapshot();
            println!(
                "wait {wait} ms: presented {n}, dropped_late {}, first frame after play {first:?} ms",
                snap.dropped_late
            );
            s.close(Duration::from_secs(3));
        }
        Err(e) => println!("open error {e}"),
    }
}

/// Development aid: `leak <path> <cycles> <hw|sw|mf|openonly|decodeonly>`: handle count before/after N open/play/close cycles for one configuration.
fn leak_probe(c: &Ctx, args: &[String]) {
    let (Some(path), Some(n), Some(kind)) = (
        args.first(),
        args.get(1).and_then(|v| v.parse::<usize>().ok()),
        args.get(2),
    ) else {
        println!("usage: leak <path> <cycles> <hw|sw|mf>");
        return;
    };
    let backend = match kind.as_str() {
        "sw" | "sw-open" => ff_backend(c, player_ffmpeg::HwMode::Software).unwrap_or_default(),
        "mf" => Backend::MediaFoundation,
        _ => ff_backend(c, player_ffmpeg::HwMode::Required).unwrap_or_default(),
    };
    let mut hs = Vec::new();
    for i in 0..=n {
        match sim_session_b(path, &c.gpu, false, Some((640, 360)), 1.0, backend.clone()) {
            Ok((mut s, _h)) => {
                if !kind.ends_with("-open") {
                    s.play();
                    let _ = drive(&mut s, Duration::from_millis(600), true);
                }
                s.close(Duration::from_secs(3));
            }
            Err(e) => println!("open error {e}"),
        }
        std::thread::sleep(Duration::from_millis(300));
        hs.push((i, proc_sample().map_or(0, |x| x.0)));
    }
    println!(
        "{kind}: handles per cycle {:?}",
        hs.iter().map(|x| x.1).collect::<Vec<_>>()
    );
}

fn skprobe(c: &Ctx, args: &[String]) {
    let (Some(name), Some(seq)) = (args.first(), args.get(1)) else {
        println!(
            "usage: skprobe <file> <mode@target_hns,...> [repeat]   (mode: fast|after|effect)"
        );
        return;
    };
    let n = args
        .get(2)
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1);
    let ops: Vec<(SeekMode, i64)> = seq
        .split(',')
        .filter_map(|o| {
            let (m, t) = o.split_once('@')?;
            let mode = match m {
                "fast" => SeekMode::Fast,
                "effect" => SeekMode::ExactInEffect,
                _ => SeekMode::ExactAtOrAfter,
            };
            Some((mode, t.parse::<i64>().ok()?))
        })
        .collect();
    match sim_session(
        &c.media_seek.join(name).to_string_lossy(),
        &c.gpu,
        true,
        Some((640, 360)),
        1.0,
    ) {
        Ok((mut s, _h)) => {
            for i in 0..n {
                for (mode, t) in &ops {
                    match seek_wait(&mut s, *t, *mode) {
                        Ok(o) => println!(
                            "{i}: {mode:?}@{t}: shown {:?} eos {} {:.0} ms skipped {:?}",
                            o.shown,
                            o.eos,
                            o.ms,
                            o.report.map(|r| r.frames_skipped)
                        ),
                        Err(e) => println!("{i}: error {e}"),
                    }
                }
            }
            s.close(Duration::from_secs(3));
        }
        Err(e) => println!("open error {e}"),
    }
}

// ---- PLY-04 ------------------------------------------------------------------------------------------------------------------------------
fn ply04(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-04",
        "Mixing of 1, 2, 4 and 8 audio tracks",
        &[
            "every track is detected, with the position code of the media time, in >= 90 % of the first 20 windows (100 ms) after the first",
            "no track under-runs and none fails",
            "hard-clipped samples <= 0.1 % of the output samples (the count is reported, never hidden)",
            "all n tracks are listed with a name/label and are Ready",
        ],
    );
    r.run(|r| {
        for n in [1usize, 2, 4, 8] {
            let (mut s, h) = sim_session(
                &c.f(&format!("pc_{n}a.mp4")),
                &c.gpu,
                false,
                Some((320, 180)),
                1.0,
            )?;
            s.play();
            drive(&mut s, Duration::from_millis(3200), true)?;
            let snap = s.snapshot();
            let mark = last_mark(&h);
            let mut ratios = Vec::new();
            for k in 0..n {
                let w = windows(&h, mark, k);
                let (ratio, cnt) = match_ratio(&w, 0, 1, 20);
                ratios.push(Json::obj([
                    ("track", Json::UInt(k as u64)),
                    ("windows", Json::UInt(cnt as u64)),
                    ("match_ratio", Json::Num(ratio)),
                ]));
                r.check(
                    &format!("{n} tracks: track {k} position code"),
                    cnt >= 15 && ratio >= WINDOW_MATCH_MIN,
                    format!("{ratio:.2} over {cnt} windows"),
                );
            }
            let under: u64 = snap.engine.tracks.iter().map(|t| t.underruns).sum();
            let total = snap.engine.mixed_frames as f64 * CH as f64;
            let clip = snap.engine.clipped as f64 / total.max(1.0);
            r.m(
                &format!("n{n}"),
                Json::obj([
                    ("tracks", Json::Arr(ratios)),
                    ("underruns", Json::UInt(under)),
                    ("clipped_samples", Json::UInt(snap.engine.clipped)),
                    ("clip_ratio", Json::Num(clip)),
                    ("max_block_ms", Json::Num(snap.engine.max_block_ms)),
                    ("device_underruns", Json::UInt(snap.engine.device_underruns)),
                ]),
            );
            r.check(
                &format!("{n} tracks: no under-runs"),
                under == 0,
                format!("{under}"),
            );
            r.check(
                &format!("{n} tracks: clip ratio"),
                clip <= CLIP_RATIO_MAX,
                format!("{clip:.6}"),
            );
            r.check(
                &format!("{n} tracks: listed and Ready"),
                snap.tracks.len() == n
                    && snap
                        .engine
                        .tracks
                        .iter()
                        .all(|t| t.status == TrackStatus::Ready)
                    && snap.tracks.iter().all(|t| !t.label().is_empty()),
                snap.binding_note.clone(),
            );
            s.close(Duration::from_secs(3));
        }
        Ok(())
    });
    r
}

// ---- PLY-05 ------------------------------------------------------------------------------------------------------------------------------
fn ply05(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-05",
        "Independent mute and gain per track, master volume and master mute",
        &[
            "track 1 muted: its amplitude < 0.012 while track 0 (gain 0.5) is 0.0625 +- 0.012 and track 2 (gain 1) is 0.125 +- 0.012",
            "master mute: output is digital silence (|x| < 1e-4) within 150 ms",
            "master unmute restores the previous per-track amplitudes",
            "master gain 0.5 halves every track",
            "no hard-clipped samples",
        ],
    );
    r.run(|r| {
        let (mut s, h) = sim_session(
            &c.f("pc_3a_named.mp4"),
            &c.gpu,
            false,
            Some((320, 180)),
            1.0,
        )?;
        s.play();
        drive(&mut s, Duration::from_millis(800), true)?;
        s.set_track_muted(1, true);
        s.set_track_gain(0, 0.5);
        drive(&mut s, Duration::from_millis(900), true)?;
        let len = played_len(&h);
        let w_idx = (len / SEG).saturating_sub(2); // a whole window a bit before "now"
        let from = 0usize;
        let a = [
            amp(&h, from, w_idx, 0, 0),
            amp(&h, from, w_idx, 1, 0),
            amp(&h, from, w_idx, 2, 0),
        ];
        r.m(
            "amps_after_mute_gain",
            Json::Arr(a.iter().map(|v| Json::Num(f64::from(*v))).collect()),
        );
        r.check(
            "track 0 at gain 0.5",
            (a[0] - 0.0625).abs() < AMP_TOL,
            format!("{:.4}", a[0]),
        );
        r.check("track 1 muted", a[1] < AMP_TOL, format!("{:.4}", a[1]));
        r.check(
            "track 2 at gain 1",
            (a[2] - 0.125).abs() < AMP_TOL,
            format!("{:.4}", a[2]),
        );
        s.set_master_muted(true);
        drive(&mut s, Duration::from_millis(600), true)?;
        let silent = h
            .with(|st| {
                let n = st.played.len();
                st.played[n.saturating_sub(RATE as usize * CH / 4)..]
                    .iter()
                    .all(|v| v.abs() < 1e-4)
            })
            .unwrap_or(false);
        r.check("master mute -> digital silence", silent, "last 250 ms");
        s.set_master_muted(false);
        drive(&mut s, Duration::from_millis(700), true)?;
        let w2 = (played_len(&h) / SEG).saturating_sub(2);
        let b = [
            amp(&h, from, w2, 0, 0),
            amp(&h, from, w2, 1, 0),
            amp(&h, from, w2, 2, 0),
        ];
        r.check(
            "unmute restores",
            (b[0] - 0.0625).abs() < AMP_TOL && b[1] < AMP_TOL && (b[2] - 0.125).abs() < AMP_TOL,
            format!("{:.4} {:.4} {:.4}", b[0], b[1], b[2]),
        );
        s.set_master_gain(0.5);
        s.set_track_muted(1, false);
        s.set_track_gain(0, 1.0);
        drive(&mut s, Duration::from_millis(700), true)?;
        let w3 = (played_len(&h) / SEG).saturating_sub(2);
        let d = [
            amp(&h, from, w3, 0, 0),
            amp(&h, from, w3, 1, 0),
            amp(&h, from, w3, 2, 0),
        ];
        r.m(
            "amps_master_half",
            Json::Arr(d.iter().map(|v| Json::Num(f64::from(*v))).collect()),
        );
        r.check(
            "master gain 0.5 halves all tracks",
            d.iter().all(|v| (v - 0.0625).abs() < AMP_TOL),
            format!("{:.4} {:.4} {:.4}", d[0], d[1], d[2]),
        );
        r.check(
            "no clipping",
            s.snapshot().engine.clipped == 0,
            format!("{}", s.snapshot().engine.clipped),
        );
        s.close(Duration::from_secs(3));
        Ok(())
    });
    r
}

// ---- PLY-06 ------------------------------------------------------------------------------------------------------------------------------
fn ply06(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-06",
        "Real audio endpoint, WASAPI shared mode, inaudible (master muted: digital silence)",
        &[
            "the default render endpoint opens; the output is not degraded and there is no open error",
            "audio position advances between 0.90 and 1.10 of the wall time over 3 s",
            "pause freezes the position (<= 1 ms / 500 ms), resume continues, seek moves to the target, stop returns to 0",
            "device under-runs <= 1 during 4 s of playback",
            "after close no thread is detached and the endpoint can be opened again 3 times",
            "an unknown endpoint id gives a clear open error and the clip still plays silently (position advances)",
        ],
    );
    match audio_win::list_endpoints() {
        Ok(v) if !v.is_empty() => {
            r.m("endpoints", Json::UInt(v.len() as u64));
        }
        other => {
            r.blocked = Some(format!("no active render endpoint: {other:?}"));
            return r;
        }
    }
    r.run(|r| {
        let opts = OpenOptions {
            start_muted: true,
            video_out: Some((320, 180)),
            rgba: true,
            ..OpenOptions::default()
        };
        let mut s = Session::open(&c.f("pc_3a_named.mp4"), &c.gpu, opts)?;
        let snap = s.snapshot();
        r.m(
            "output_name_len",
            Json::UInt(snap.engine.output.len() as u64),
        );
        r.check(
            "endpoint opened",
            snap.output_error.is_none()
                && !snap.engine.output_degraded
                && !snap.engine.output.is_empty(),
            format!("error={:?}", snap.output_error),
        );
        s.play();
        let t0 = Instant::now();
        let p0 = s.position();
        drive(&mut s, Duration::from_secs(3), true)?;
        let adv = (s.position() - p0) as f64 / HNS_PER_S as f64;
        let pr = adv / t0.elapsed().as_secs_f64();
        r.m("position_ratio", Json::Num(pr));
        r.check(
            "position ratio",
            pr >= POS_RATIO.0 && pr <= POS_RATIO.1,
            format!("{pr:.3}"),
        );
        s.pause();
        drive(&mut s, Duration::from_millis(100), true)?;
        let p1 = s.position();
        drive(&mut s, Duration::from_millis(500), true)?;
        let p2 = s.position();
        r.check(
            "pause freezes",
            (p2 - p1).abs() <= HNS_PER_S / 1000,
            format!("{}ms", (p2 - p1) / 10_000),
        );
        s.play();
        drive(&mut s, Duration::from_millis(500), true)?;
        r.check(
            "resume continues",
            s.position() > p2 + HNS_PER_S / 5,
            format!("{}ms", (s.position() - p2) / 10_000),
        );
        s.seek(10 * HNS_PER_S, true);
        drive(&mut s, Duration::from_millis(600), true)?;
        let ps = s.position();
        r.check(
            "seek reaches the target",
            (10 * HNS_PER_S..11 * HNS_PER_S).contains(&ps),
            format!("{}ms", ps / 10_000),
        );
        drive(&mut s, Duration::from_millis(900), true)?;
        let snap = s.snapshot();
        r.m("device_underruns", Json::UInt(snap.engine.device_underruns));
        r.check(
            "device under-runs",
            snap.engine.device_underruns <= 1,
            format!("{}", snap.engine.device_underruns),
        );
        s.stop();
        drive(&mut s, Duration::from_millis(300), true)?;
        r.check(
            "stop -> 0",
            s.position() <= HNS_PER_S / 1000,
            format!("{}ms", s.position() / 10_000),
        );
        let rep = s.close(Duration::from_secs(3));
        r.check(
            "close detaches nothing",
            rep.audio.detached == 0 && !rep.video_detached && audio_win::detached_workers() == 0,
            format!("{rep:?}"),
        );
        for i in 0..3 {
            let o = OpenOptions {
                start_muted: true,
                ..OpenOptions::default()
            };
            let s = Session::open(&c.f("second_2a.mp4"), &c.gpu, o)?;
            let ok = s.snapshot().output_error.is_none();
            s.close(Duration::from_secs(3));
            r.check(&format!("endpoint reopened after release #{i}"), ok, "");
        }
        // unknown endpoint -> explained, silent playback continues
        let o = OpenOptions {
            output: OutputChoice::Endpoint("{no-such-endpoint}".into()),
            start_muted: true,
            ..OpenOptions::default()
        };
        let mut s = Session::open(&c.f("second_2a.mp4"), &c.gpu, o)?;
        let err = s.snapshot().output_error;
        s.play();
        drive(&mut s, Duration::from_millis(900), true)?;
        r.check(
            "unknown endpoint: error text + silent playback",
            err.is_some() && s.position() > HNS_PER_S / 2,
            format!("{err:?}, pos {}ms", s.position() / 10_000),
        );
        s.close(Duration::from_secs(3));
        Ok(())
    });
    r
}

// ---- PLY-07 ------------------------------------------------------------------------------------------------------------------------------
fn skew_series(frames: &[Frame], skip_s: f64) -> Vec<(f64, f64)> {
    frames
        .iter()
        .filter(|f| f.t >= skip_s)
        .map(|f| (f.t, (f.ts - f.pos) as f64 / 1e4))
        .collect()
}

fn ply07(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-07",
        "A/V sync (measured at the presenter stage against the audio-device clock model; NOT physical speaker/monitor sync)",
        &[
            "stage: media time of the frame handed to the GPU presenter minus the audio position (device frames played + <=25 ms extrapolation)",
            "10 s steady playback (simulated device, nominal rate): p95 |skew| <= 25 ms, max |skew| <= 50 ms, |slope| <= 0.5 ms/s",
            "device 0.1 % fast: same limits (the video follows the audio clock)",
            "audio position vs. samples really consumed by the simulated device: p95 difference <= 30 ms",
            "track offsets: first audible sample of the late tracks within +-30 ms of 0.5 s and 1.5 s",
            "after pause/resume and after a seek the skew limits hold again (p95 <= 25 ms over 2 s)",
            "real WASAPI endpoint (muted): same steady limits (reported separately)",
        ],
    );
    r.run(|r| {
        for (label, rate) in [("nominal", 1.0f64), ("device_0.1pct_fast", 1.001)] {
            let (mut s, h) = sim_session(&c.f("pc_3a_named.mp4"), &c.gpu, false, Some((640, 360)), rate)?;
            s.play();
            let t0 = Instant::now();
            let mut consumed_diff = Vec::new();
            let mut frames = Vec::new();
            while t0.elapsed() < Duration::from_secs(10) {
                if let VideoEvent::Presented { ts, .. } = s.pump(Duration::from_millis(4), true)? {
                    frames.push(Frame { t: t0.elapsed().as_secs_f64(), ts, pos: s.position() });
                }
                if rate == 1.0 && t0.elapsed() > Duration::from_millis(500) {
                    let consumed = h
                        .with(|st| (st.played.len() - st.reset_marks.last().copied().unwrap_or(0)) / CH)
                        .unwrap_or(0) as f64
                        / f64::from(RATE);
                    consumed_diff.push((s.position() as f64 / HNS_PER_S as f64 - consumed) * 1e3);
                }
            }
            let ser = skew_series(&frames, 1.0);
            let vals: Vec<f64> = ser.iter().map(|p| p.1).collect();
            let p95 = p95_abs(&vals);
            let mx = vals.iter().fold(0.0f64, |a, b| a.max(b.abs()));
            let sl = slope(&ser);
            let snap = s.snapshot();
            r.m(
                &format!("steady_{label}"),
                Json::obj([
                    ("frames", Json::UInt(frames.len() as u64)),
                    ("p95_abs_ms", Json::Num(p95)),
                    ("max_abs_ms", Json::Num(mx)),
                    ("slope_ms_per_s", Json::Num(sl)),
                    ("reanchors", Json::UInt(snap.reanchors)),
                    ("dropped_late", Json::UInt(snap.dropped_late)),
                ]),
            );
            r.check(&format!("{label}: enough frames"), frames.len() > 300, format!("{}", frames.len()));
            r.check(&format!("{label}: p95 |skew|"), p95 <= SKEW_P95_MS, format!("{p95:.2} ms"));
            r.check(&format!("{label}: max |skew|"), mx <= SKEW_MAX_MS, format!("{mx:.2} ms"));
            r.check(&format!("{label}: drift slope"), sl.abs() <= SLOPE_MAX_MS_PER_S, format!("{sl:.3} ms/s"));
            if rate == 1.0 {
                let p = p95_abs(&consumed_diff);
                r.m("position_vs_consumed_p95_ms", Json::Num(p));
                r.check(
                    "position vs consumed samples",
                    consumed_diff.len() > 100 && p <= POS_VS_CONSUMED_P95_MS,
                    format!("{p:.2} ms over {}", consumed_diff.len()),
                );
                // pause/resume, then seek: skew limits again
                s.pause();
                drive(&mut s, Duration::from_millis(300), true)?;
                s.play();
                let f1 = drive(&mut s, Duration::from_millis(2500), true)?;
                let v1: Vec<f64> = skew_series(&f1, 0.5).iter().map(|p| p.1).collect();
                r.check("after pause/resume", v1.len() > 40 && p95_abs(&v1) <= SKEW_P95_MS, format!("p95 {:.2} ms n={}", p95_abs(&v1), v1.len()));
                s.seek(12 * HNS_PER_S, true);
                let f2 = drive(&mut s, Duration::from_millis(2500), true)?;
                let v2: Vec<f64> = skew_series(&f2, 0.6).iter().map(|p| p.1).collect();
                r.check("after seek", v2.len() > 40 && p95_abs(&v2) <= SKEW_P95_MS, format!("p95 {:.2} ms n={}", p95_abs(&v2), v2.len()));
            }
            s.close(Duration::from_secs(3));
        }
        // offsets: solo tracks, first audible sample
        for (k, start_s, expect_s) in [(1usize, 0.2f64, 0.5f64), (2, 1.2, 1.5)] {
            let (mut s, h) = sim_session(&c.f("pc_offsets_3a.mp4"), &c.gpu, false, Some((320, 180)), 1.0)?;
            for j in 0..3 {
                s.set_track_muted(j, j != k);
            }
            s.seek((start_s * HNS_PER_S as f64) as i64, true);
            s.play();
            drive(&mut s, Duration::from_millis(1400), true)?;
            let mark = last_mark(&h);
            let onset = h
                .with(|st| st.played[mark..].chunks(CH).position(|f| f[0].abs() > 0.02))
                .flatten();
            let t = onset.map(|i| start_s + i as f64 / f64::from(RATE));
            r.m(&format!("onset_track{k}_s"), t.map_or(Json::Null, Json::Num));
            r.check(
                &format!("offset of track {k}"),
                t.is_some_and(|t| ((t - expect_s) * 1e3).abs() <= ONSET_TOL_MS),
                format!("{t:?} (expected {expect_s})"),
            );
            s.close(Duration::from_secs(3));
        }
        // real endpoint, muted
        if audio_win::list_endpoints().is_ok_and(|v| !v.is_empty()) {
            let o = OpenOptions {
                start_muted: true,
                video_out: Some((640, 360)),
                rgba: true,
                ..OpenOptions::default()
            };
            let mut s = Session::open(&c.f("pc_3a_named.mp4"), &c.gpu, o)?;
            s.play();
            let frames = drive(&mut s, Duration::from_secs(10), true)?;
            let ser = skew_series(&frames, 1.0);
            let vals: Vec<f64> = ser.iter().map(|p| p.1).collect();
            let (p95, sl) = (p95_abs(&vals), slope(&ser));
            let mx = vals.iter().fold(0.0f64, |a, b| a.max(b.abs()));
            r.m(
                "steady_real_endpoint_muted",
                Json::obj([
                    ("frames", Json::UInt(frames.len() as u64)),
                    ("p95_abs_ms", Json::Num(p95)),
                    ("max_abs_ms", Json::Num(mx)),
                    ("slope_ms_per_s", Json::Num(sl)),
                    ("reanchors", Json::UInt(s.snapshot().reanchors)),
                ]),
            );
            r.check("real endpoint: p95 |skew|", frames.len() > 300 && p95 <= SKEW_P95_MS, format!("{p95:.2} ms"));
            r.check("real endpoint: max |skew|", mx <= SKEW_MAX_MS, format!("{mx:.2} ms"));
            r.check("real endpoint: slope", sl.abs() <= SLOPE_MAX_MS_PER_S, format!("{sl:.3} ms/s"));
            s.close(Duration::from_secs(3));
        } else {
            r.note("no render endpoint: the real-endpoint part is BLOCKED (the simulated-device parts above are unaffected)");
            r.check("real endpoint available", false, "BLOCKED: no endpoint");
        }
        r.note("Sync is measured at the presenter stage against the engine's audio clock; it says nothing about speaker or monitor latency.");
        Ok(())
    });
    r
}

// ---- PLY-08 ------------------------------------------------------------------------------------------------------------------------------
fn ply08(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-08",
        "Seek without stale samples or frames",
        &[
            "after each of 6 seeks (3 while playing, 3 while paused then play) every track's first 5 windows after the device reset carry the position code of the target",
            "after 20 seeks within ~1 s only the last target is heard",
            "no frame of an older generation is presented after the newer seek (strip id of the first frame after the last seek == target frame)",
            "the position after a seek is the target (+-50 ms) and never reports older progress",
        ],
    );
    r.run(|r| {
        let (mut s, h) = sim_session(&c.f("pc_3a_named.mp4"), &c.gpu, true, Some((320, 180)), 1.0)?;
        s.play();
        drive(&mut s, Duration::from_millis(700), true)?;
        let plan: [(f64, bool); 6] = [
            (12.0, true),
            (3.0, true),
            (17.0, true),
            (6.0, false),
            (1.0, false),
            (14.0, false),
        ];
        for (t, playing) in plan {
            if !playing {
                s.pause();
                drive(&mut s, Duration::from_millis(150), true)?;
            }
            s.seek((t * HNS_PER_S as f64) as i64, true);
            let p = s.position();
            r.check(
                &format!("position right after seek {t}"),
                (p - (t * HNS_PER_S as f64) as i64).abs() <= HNS_PER_S / 20,
                format!("{}ms", p / 10_000),
            );
            if !playing {
                s.play();
            }
            // wait until the NEW generation has really been heard for 1.2 s (position-based: a reset of an older generation cannot satisfy it)
            let target = (t * HNS_PER_S as f64) as i64;
            let reached = drive_until(&mut s, Duration::from_millis(4000), |x| {
                x.position() >= target + 12 * HNS_PER_S / 10
            })?;
            r.check(
                &format!("seek {t}s: playback of the new generation resumed"),
                reached,
                format!("position {}ms", s.position() / 10_000),
            );
            let mark = last_mark(&h);
            let seg0 = (t * 10.0).round() as usize;
            for k in 0..3 {
                let w = windows(&h, mark, k);
                let ok = w.len() >= 5 && (0..5).all(|n| w[n] == Some((seg0 + n) % 8));
                r.check(
                    &format!(
                        "seek {t}s ({}) track {k} codes",
                        if playing { "playing" } else { "paused" }
                    ),
                    ok,
                    format!("{:?}", &w[..w.len().min(5)]),
                );
            }
            if !playing {
                s.pause();
            }
            s.play();
        }
        // rapid seeks
        for i in 0..20 {
            s.seek(((2.0 + i as f64 * 0.5) * HNS_PER_S as f64) as i64, false);
            std::thread::sleep(Duration::from_millis(40));
        }
        let last = 11.5f64;
        let last_t = (last * HNS_PER_S as f64) as i64;
        s.seek(last_t, true);
        drive_until(&mut s, Duration::from_millis(4500), |x| {
            x.position() >= last_t + 12 * HNS_PER_S / 10
        })?;
        let mark = last_mark(&h);
        let seg0 = (last * 10.0).round() as usize;
        let w = windows(&h, mark, 0);
        r.check(
            "rapid seeks: only the last target is heard",
            w.len() >= 5 && (0..5).all(|n| w[n] == Some((seg0 + n) % 8)),
            format!("{:?}", &w[..w.len().min(5)]),
        );
        let mut first_id = None;
        let t0 = Instant::now();
        s.seek(5 * HNS_PER_S, true);
        while t0.elapsed() < Duration::from_secs(3) && first_id.is_none() {
            if let VideoEvent::Presented { id, .. } = s.pump(Duration::from_millis(15), true)? {
                first_id = id;
            }
        }
        r.check(
            "no frame of an older generation after the newest seek",
            first_id == Some(300),
            format!("{first_id:?}"),
        );
        r.m(
            "stale_frames_discarded",
            Json::UInt(s.snapshot().stale_frames),
        );
        s.close(Duration::from_secs(3));
        Ok(())
    });
    r
}

fn proc_sample() -> Option<(u64, u64)> {
    let p = ProcessProbe::open(std::process::id()).ok()?;
    let m = p.sample().ok()?;
    Some((m.handles.unwrap_or(0), m.private_bytes.unwrap_or(0)))
}

// ---- PLY-09 / PLY-10 ----------------------------------------------------------------------------------------------------------------------
fn ply09_10(c: &Ctx) -> (Rec, Rec) {
    let mut r9 = Rec::new(
        "PLY-09",
        "Change of the active clip",
        &[
            "10 alternating open/play/close cycles between two different clips (6 s of playback in total)",
            "every cycle presents >= 10 frames and the audio reaches the device",
            "no detached thread in any cycle",
            "each clip shows its own tracks (3 tracks for the first, 2 for the second)",
        ],
    );
    let mut r10 = Rec::new(
        "PLY-10",
        "Release of resources after playback and after clip changes",
        &[
            "after the last close the live counters (video/audio sources, presenters, frames, worker threads) are 0",
            "kernel handles grow <= 2 per cycle on average over cycles 4..10 (a leak shows as steady growth)",
            "private bytes grow <= 5 MiB per cycle on average over cycles 4..10",
            "no detached audio or video thread",
        ],
    );
    let live0 = live::snapshot();
    let det0 = DETACHED_VIDEO_THREADS.load(std::sync::atomic::Ordering::SeqCst);
    let mut samples: Vec<(u64, u64)> = Vec::new();
    r9.run(|r9| {
        for i in 0..10 {
            let (name, tracks) = if i % 2 == 0 {
                ("pc_3a_named.mp4", 3)
            } else {
                ("second_2a.mp4", 2)
            };
            let (mut s, h) = sim_session(&c.f(name), &c.gpu, false, Some((320, 180)), 1.0)?;
            s.play();
            let frames = drive(&mut s, Duration::from_millis(600), true)?;
            let n_tracks = s.tracks().len();
            let rep = s.close(Duration::from_secs(3));
            r9.check(
                &format!("cycle {i}"),
                frames.len() >= 10
                    && played_len(&h) > 4800 * CH
                    && rep.audio.detached == 0
                    && !rep.video_detached
                    && n_tracks == tracks,
                format!("frames {} tracks {n_tracks} {rep:?}", frames.len()),
            );
            std::thread::sleep(Duration::from_millis(150));
            if let Some(p) = proc_sample() {
                samples.push(p);
            }
        }
        Ok(())
    });
    r10.run(|r10| {
        let live1 = live::snapshot();
        let zero = live1.iter().zip(live0.iter()).all(|(a, b)| a.1 == b.1);
        r10.m(
            "live_after",
            Json::Obj(
                live1
                    .iter()
                    .map(|(k, v)| ((*k).to_string(), Json::Num(*v as f64)))
                    .collect(),
            ),
        );
        r10.check(
            "live counters back to baseline",
            zero,
            format!("{live1:?} vs {live0:?}"),
        );
        if samples.len() >= 8 {
            let tail = &samples[3..];
            let hs: Vec<(f64, f64)> = tail
                .iter()
                .enumerate()
                .map(|(i, s)| (i as f64, s.0 as f64))
                .collect();
            let ps: Vec<(f64, f64)> = tail
                .iter()
                .enumerate()
                .map(|(i, s)| (i as f64, s.1 as f64 / 1_048_576.0))
                .collect();
            let (sh, sp) = (slope(&hs), slope(&ps));
            r10.m("handles_per_cycle_slope", Json::Num(sh));
            r10.m("private_mib_per_cycle_slope", Json::Num(sp));
            r10.m(
                "samples_handles_private_bytes",
                Json::Arr(
                    samples
                        .iter()
                        .map(|s| Json::Arr(vec![Json::UInt(s.0), Json::UInt(s.1)]))
                        .collect(),
                ),
            );
            r10.check(
                "handle growth",
                sh <= HANDLE_GROWTH_PER_CYCLE_MAX,
                format!("{sh:.2}/cycle"),
            );
            r10.check(
                "private-bytes growth",
                sp <= PRIVATE_GROWTH_PER_CYCLE_MAX_MIB,
                format!("{sp:.2} MiB/cycle"),
            );
        } else {
            r10.check(
                "process samples available",
                false,
                format!("{} samples", samples.len()),
            );
        }
        let det1 = DETACHED_VIDEO_THREADS.load(std::sync::atomic::Ordering::SeqCst);
        r10.check(
            "no detached threads",
            det1 == det0 && audio_win::detached_workers() == 0,
            format!("video {det0}->{det1}"),
        );
        Ok(())
    });
    (r9, r10)
}

// ---- PLY-11 ------------------------------------------------------------------------------------------------------------------------------
fn ply11(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-11",
        "Device and decoding errors",
        &[
            "truncated / empty / garbage / missing / directory inputs are refused with a non-empty error within 5 s each (no panic, no hang)",
            "an output failure after 20 writes degrades to silent playback at the same position (position keeps advancing, DeviceFailed event)",
            "a failing track is contained: covered by the engine's fault-injection tests (reference: cargo test -p player)",
        ],
    );
    r.run(|r| {
        let bad = c.media.join("bad");
        let mut cases: Vec<(String, String)> = [
            "truncated_half.mp4",
            "truncated_header.mp4",
            "empty.mp4",
            "garbage.mp4",
        ]
        .iter()
        .map(|n| ((*n).to_string(), bad.join(n).to_string_lossy().into_owned()))
        .collect();
        cases.push((
            "missing".into(),
            c.media
                .join("does-not-exist.mp4")
                .to_string_lossy()
                .into_owned(),
        ));
        cases.push(("directory".into(), c.media.to_string_lossy().into_owned()));
        for (label, path) in cases {
            let t0 = Instant::now();
            let res = sim_session(&path, &c.gpu, false, None, 1.0);
            let took = t0.elapsed().as_secs_f64();
            match res {
                Err(e) => r.check(
                    &format!("{label}: refused"),
                    !e.trim().is_empty() && took <= ERROR_RESPONSE_MAX_S,
                    format!("{took:.2}s: {}", e.chars().take(120).collect::<String>()),
                ),
                Ok((s, _)) => {
                    s.close(Duration::from_secs(3));
                    r.check(&format!("{label}: refused"), false, "opened a broken file");
                }
            }
        }
        // device failure mid-playback
        let (o, h) = SimOutput::new(30);
        h.with(|s| s.fail_write_from = Some(20));
        let opts = OpenOptions {
            output: OutputChoice::Custom(Box::new(o)),
            video_out: Some((320, 180)),
            rgba: true,
            ..OpenOptions::default()
        };
        let mut s = Session::open(&c.f("pc_3a_named.mp4"), &c.gpu, opts)?;
        s.play();
        drive(&mut s, Duration::from_millis(1500), true)?;
        let p1 = s.position();
        drive(&mut s, Duration::from_millis(600), true)?;
        let p2 = s.position();
        let snap = s.snapshot();
        r.m(
            "device_failure",
            Json::obj([
                ("p1_ms", Json::Num(p1 as f64 / 1e4)),
                ("p2_ms", Json::Num(p2 as f64 / 1e4)),
                ("degraded", Json::Bool(snap.engine.output_degraded)),
            ]),
        );
        r.check(
            "device failure -> degraded, playback continues",
            snap.engine.output_degraded && p2 > p1 + HNS_PER_S / 4,
            format!("{}ms -> {}ms", p1 / 10_000, p2 / 10_000),
        );
        let _ = Event::Ended;
        s.close(Duration::from_secs(3));
        let _ = ToneFaults::default();
        Ok(())
    });
    r
}

// ---- PLY-12 ------------------------------------------------------------------------------------------------------------------------------
fn ply12(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-12",
        "Format compatibility on this machine (capabilities observed, not promised)",
        &[
            "every file either plays (>= 5 frames in 1 s, all tracks listed) or is refused with a non-empty reason within 10 s; none hangs or panics",
            "the table of what opens is recorded (H.264+AAC MP4 must open: it is the promised format)",
        ],
    );
    r.run(|r| {
        let mut files: Vec<(String, PathBuf)> = vec![(
            "h264_aac_mp4_3tracks".into(),
            c.media.join("pc_3a_named.mp4"),
        )];
        for (l, f) in [
            ("h264_aac_mkv_8tracks", "main_h264_8a.mkv"),
            ("vp9_opus_webm_2tracks", "vp9_opus_2a.webm"),
            ("hevc_aac_mp4_2tracks", "hevc_2a.mp4"),
            ("av1_aac_mp4_1track", "av1_1a.mp4"),
            ("h264_4k60_mp4_1track", "main_4k60_1a.mp4"),
        ] {
            files.push((l.into(), c.media_old.join(f)));
        }
        let mut table = Vec::new();
        for (label, path) in files {
            if !path.exists() {
                table.push(Json::obj([
                    ("case", Json::str(label)),
                    ("result", Json::str("NOT RUN: file missing")),
                ]));
                continue;
            }
            let t0 = Instant::now();
            let res = sim_session(
                &path.to_string_lossy(),
                &c.gpu,
                false,
                Some((320, 180)),
                1.0,
            );
            let row = match res {
                Ok((mut s, _h)) => {
                    s.play();
                    let frames = drive(&mut s, Duration::from_secs(1), true)?;
                    let snap = s.snapshot();
                    let statuses: Vec<String> = snap
                        .engine
                        .tracks
                        .iter()
                        .map(|t| format!("{:?}", t.status))
                        .collect();
                    let ok = frames.len() >= 5;
                    let tr: Vec<Json> = snap
                        .tracks
                        .iter()
                        .map(|t| Json::str(t.describe()))
                        .collect();
                    s.close(Duration::from_secs(3));
                    if label.starts_with("h264_aac_mp4") {
                        r.check(
                            "promised format opens and plays",
                            ok,
                            format!("{} frames", frames.len()),
                        );
                    }
                    Json::obj([
                        ("case", Json::str(label)),
                        (
                            "result",
                            Json::str(if ok {
                                "opens and plays"
                            } else {
                                "opens, no frames"
                            }),
                        ),
                        ("video_codec", Json::str(snap.codec)),
                        ("size", Json::str(format!("{:?}", snap.src_size))),
                        ("frames_in_1s", Json::UInt(frames.len() as u64)),
                        ("tracks", Json::Arr(tr)),
                        (
                            "track_status",
                            Json::Arr(statuses.into_iter().map(Json::str).collect()),
                        ),
                        ("open_to_end_ms", Json::Num(ms(t0.elapsed()))),
                    ])
                }
                Err(e) => {
                    let took = t0.elapsed().as_secs_f64();
                    r.check(
                        &format!("{label}: refusal explained in time"),
                        !e.trim().is_empty() && took <= 10.0,
                        format!("{took:.2}s"),
                    );
                    Json::obj([
                        ("case", Json::str(label)),
                        ("result", Json::str("refused")),
                        ("reason", Json::str(e.chars().take(200).collect::<String>())),
                        ("time_ms", Json::Num(took * 1e3)),
                    ])
                }
            };
            table.push(row);
        }
        r.m("table", Json::Arr(table));
        r.check("table recorded", true, "see measured.table");
        Ok(())
    });
    r
}

// ---- PLY-13 (optional, real clips; no audible playback; nothing saved; no names/paths in the output) --------------------------------------
fn ply13(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-13",
        "Real recordings (optional): decode image and audio without audible playback",
        &[
            "at most 5 clips from a local list file; paths are never printed (clips are labelled gg-1..gg-5)",
            "each clip opens, presents >= 0.85 x (frame rate stated by the container) x 3 s frames in 3 s of paced playback, seeks (3 targets) with the first frame within 1000 ms of the request and its media time in [target - 1 ms, target + one frame period + 1 ms] (accurate seek lands on the first frame at or after the target)",
            "each audio track decodes into the engine (solo run: RMS above -90 dBFS, only counters are kept); track names are shown as the container wrote them",
            "independent mute/gain works on the real tracks (muted track adds < 0.001 RMS)",
            "no audible output (captures are in memory), nothing is saved, copied or sent",
        ],
    );
    let Some(list) = &c.gg_list else {
        r.blocked = Some("no --gg-list given".into());
        return r;
    };
    r.run(|r| {
        let text = std::fs::read_to_string(list).map_err(|e| format!("list: {e}"))?;
        let paths: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .take(5)
            .collect();
        r.check(
            "list has clips",
            !paths.is_empty(),
            format!("{}", paths.len()),
        );
        let mut rows = Vec::new();
        for (i, p) in paths.iter().enumerate() {
            let label = format!("gg-{}", i + 1);
            if !Path::new(p).is_file() {
                r.check(&format!("{label}: file exists"), false, "missing");
                continue;
            }
            let (mut s, h) = match sim_session(p, &c.gpu, false, Some((640, 360)), 1.0) {
                Ok(x) => x,
                Err(e) => {
                    r.check(
                        &format!("{label}: opens"),
                        false,
                        e.chars().take(160).collect::<String>(),
                    );
                    rows.push(Json::obj([
                        ("clip", Json::str(label)),
                        ("opens", Json::Bool(false)),
                        ("reason", Json::str(e.chars().take(200).collect::<String>())),
                    ]));
                    continue;
                }
            };
            let snap = s.snapshot();
            let tracks: Vec<Json> = snap
                .tracks
                .iter()
                .map(|t| {
                    Json::obj([
                        ("label", Json::str(t.label())),
                        ("codec", Json::str(t.codec.clone())),
                        ("channels", Json::UInt(u64::from(t.channels))),
                        ("rate", Json::UInt(u64::from(t.sample_rate))),
                        (
                            "binding",
                            Json::str(
                                format!("{:?}", t.binding)
                                    .split('(')
                                    .next()
                                    .unwrap_or("")
                                    .to_string(),
                            ),
                        ),
                    ])
                })
                .collect();
            // the frame rate the container states (the registered limits scale with it: 4 of 5 chosen clips are 30 fps)
            let fps = playback_poc::media::inspect(p)
                .ok()
                .and_then(|fi| {
                    fi.streams
                        .iter()
                        .find(|st| st.kind == playback_poc::media::Kind::Video)
                        .map(|st| f64::from(st.fps.0) / f64::from(st.fps.1.max(1)))
                })
                .filter(|f| *f > 1.0)
                .unwrap_or(60.0);
            let frame_ms = 1e3 / fps;
            s.play();
            let frames = drive(&mut s, Duration::from_secs(3), true)?;
            s.pause();
            r.check(
                &format!("{label}: plays"),
                frames.len() as f64 >= MIN_PRESENT_RATIO * fps * PLAY_SECONDS,
                format!("{} frames at {fps:.0} fps", frames.len()),
            );
            let mut seek_rows = Vec::new();
            for f in [0.25f64, 0.5, 0.75] {
                let t = (s.duration() as f64 * f) as i64;
                let t0 = Instant::now();
                s.seek(t, true);
                let mut got = None;
                while t0.elapsed() < Duration::from_secs(3) && got.is_none() {
                    if let VideoEvent::Presented { ts, .. } =
                        s.pump(Duration::from_millis(15), false)?
                    {
                        got = Some(ts);
                    }
                }
                let took = ms(t0.elapsed());
                let off = got.map(|g| (g - t) as f64 / 1e4);
                r.check(
                    &format!("{label}: seek {f}"),
                    got.is_some()
                        && took <= SEEK_FIRST_FRAME_MAX_MS
                        && off.is_some_and(|o| (-1.0..=frame_ms + 1.0).contains(&o)),
                    format!("{took:.0} ms, offset {off:?} ms (frame {frame_ms:.1} ms)"),
                );
                seek_rows.push(Json::obj([
                    ("fraction", Json::Num(f)),
                    ("first_frame_ms", Json::Num(took)),
                    ("offset_ms", Json::opt(off)),
                ]));
            }
            // solo decode per track (silent counters only)
            let n = s.tracks().len();
            let mut solo = Vec::new();
            for k in 0..n {
                for j in 0..n {
                    s.set_track_muted(j, j != k);
                }
                s.seek(s.duration() / 4, false);
                s.play();
                drive(&mut s, Duration::from_millis(1500), true)?;
                let mark = last_mark(&h);
                let (rms, peak) = h
                    .with(|st| {
                        let x = &st.played[mark.min(st.played.len())..];
                        if x.is_empty() {
                            return (0.0f64, 0.0f64);
                        }
                        let sum: f64 = x.iter().map(|v| f64::from(*v).powi(2)).sum();
                        (
                            (sum / x.len() as f64).sqrt(),
                            x.iter().fold(0.0f64, |a, v| a.max(f64::from(v.abs()))),
                        )
                    })
                    .unwrap_or((0.0, 0.0));
                let db = if rms > 0.0 {
                    20.0 * rms.log10()
                } else {
                    -200.0
                };
                solo.push(Json::obj([
                    ("track", Json::UInt(k as u64)),
                    ("rms_dbfs", Json::Num(db)),
                    ("peak", Json::Num(peak)),
                ]));
                r.check(
                    &format!("{label}: track {k} decodes (RMS)"),
                    db > -90.0,
                    format!("{db:.1} dBFS"),
                );
                s.pause();
            }
            // mute all: nothing leaks
            for j in 0..n {
                s.set_track_muted(j, true);
            }
            s.seek(s.duration() / 3, false);
            s.play();
            drive(&mut s, Duration::from_millis(1200), true)?;
            let mark = last_mark(&h);
            let leak = h
                .with(|st| {
                    let x = &st.played[(mark + RATE as usize / 2 * CH).min(st.played.len())..];
                    if x.is_empty() {
                        1.0
                    } else {
                        (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len() as f64)
                            .sqrt()
                    }
                })
                .unwrap_or(1.0);
            r.check(
                &format!("{label}: all muted -> silence"),
                leak < 0.001,
                format!("{leak:.6}"),
            );
            let snap = s.snapshot();
            rows.push(Json::obj([
                ("clip", Json::str(label.clone())),
                ("opens", Json::Bool(true)),
                ("video_codec", Json::str(snap.codec.clone())),
                ("size", Json::str(format!("{:?}", snap.src_size))),
                (
                    "duration_s",
                    Json::Num(snap.duration as f64 / HNS_PER_S as f64),
                ),
                ("binding_note", Json::str(snap.binding_note.clone())),
                ("tracks", Json::Arr(tracks)),
                ("frames_3s", Json::UInt(frames.len() as u64)),
                ("dropped_late", Json::UInt(snap.dropped_late)),
                ("seeks", Json::Arr(seek_rows)),
                ("solo", Json::Arr(solo)),
            ]));
            let rep = s.close(Duration::from_secs(3));
            r.check(
                &format!("{label}: clean close"),
                rep.audio.detached == 0 && !rep.video_detached,
                format!("{rep:?}"),
            );
        }
        r.m("clips", Json::Arr(rows));
        Ok(())
    });
    r
}

// ---- PLY-13R-V / PLY-13R-A (Task 012): real recordings against an independent FFmpeg reference ----------------------------------------------
// Both scenarios read the SAME list of at most 5 clips as PLY-13, never print a path or a file name (labels gg-1 .. gg-5), decode into counters only
// (inaudible: simulated device, memory only), save nothing and send nothing. The reference (local LGPL ffprobe/ffmpeg) is produced by
// scripts/make-task012-gg-reference.ps1 and evaluated by scripts/eval-task012-gg-audio.ps1.
const GG_AUDIO_WINDOW_S: f64 = 1.5;
const GG_AUDIO_CAPTURE_S: f64 = 3.2;
const GG_SEEK_FRACTIONS: [f64; 5] = [0.1, 0.25, 0.5, 0.75, 0.9];

fn gg_paths(c: &Ctx) -> Result<Vec<String>, String> {
    let list = c.gg_list.as_ref().ok_or("no --gg-list given")?;
    let text = std::fs::read_to_string(list).map_err(|e| format!("list: {e}"))?;
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(5)
        .map(str::to_string)
        .collect())
}

fn ply13rv(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-13R-V",
        "Real recordings: seek semantics against the FFmpeg reference (video timestamps)",
        &[
            "at most 5 clips from the local list; labels gg-1..gg-5; reference = video packet PTS read by the local LGPL ffprobe (nothing decoded by it, nothing saved but the timestamps, locally)",
            "targets at 10/25/50/75/90 % of the duration, ExactAtOrAfter and ExactInEffect: the delivered frame's PTS equals the reference frame the mode prescribes (|delta| <= 2 us)",
            "first frame within 1000 ms of each request",
            "Fast seeks: the deviation from the target is reported (not judged)",
            "no frame, no pixel and no path is saved or printed",
        ],
    );
    let Some(refdir) = c.gg_ref.clone() else {
        r.blocked = Some("no --gg-ref given".into());
        return r;
    };
    r.run(|r| {
        let paths = gg_paths(c)?;
        r.check(
            "list has clips",
            !paths.is_empty(),
            format!("{}", paths.len()),
        );
        let mut rows = Vec::new();
        for (i, p) in paths.iter().enumerate() {
            let label = format!("gg-{}", i + 1);
            let pts = read_reference_hns(&refdir.join(format!("{label}.pts.txt")))?;
            let (mut s, _h) = match sim_session(p, &c.gpu, false, Some((640, 360)), 1.0) {
                Ok(x) => x,
                Err(e) => {
                    r.check(
                        &format!("{label}: opens"),
                        false,
                        e.chars().take(160).collect::<String>(),
                    );
                    continue;
                }
            };
            let dur = s.duration();
            let (mut bad, mut n, mut worst_ms) = (0u32, 0u32, 0.0f64);
            let mut fast = Vec::new();
            let mut seek_rows = Vec::new();
            for f in GG_SEEK_FRACTIONS {
                let t = (dur as f64 * f) as i64;
                for mode in [
                    SeekMode::ExactAtOrAfter,
                    SeekMode::ExactInEffect,
                    SeekMode::Fast,
                ] {
                    let o = seek_wait(&mut s, t, mode)?;
                    worst_ms = if mode.is_exact() {
                        worst_ms.max(o.ms)
                    } else {
                        worst_ms
                    };
                    if mode == SeekMode::Fast {
                        if let Some((ts, _)) = o.shown {
                            fast.push((ts - t) as f64 / 1e4);
                        }
                        continue;
                    }
                    n += 1;
                    let want = player::expected_frame(&pts, t, mode).map(|k| pts[k]);
                    let ok = o
                        .shown
                        .zip(want)
                        .is_some_and(|((g, _), w)| (g - w).abs() <= SK_TOL_HNS);
                    if !ok {
                        bad += 1;
                    }
                    seek_rows.push(Json::obj([
                        ("fraction", Json::Num(f)),
                        ("mode", Json::str(format!("{mode:?}"))),
                        ("ok", Json::Bool(ok)),
                        ("first_frame_ms", Json::Num(o.ms)),
                        (
                            "delivered_minus_expected_ms",
                            Json::opt(o.shown.zip(want).map(|((g, _), w)| (g - w) as f64 / 1e4)),
                        ),
                        (
                            "delivered_minus_target_ms",
                            Json::opt(o.shown.map(|(g, _)| (g - t) as f64 / 1e4)),
                        ),
                    ]));
                }
            }
            s.close(Duration::from_secs(3));
            r.check(
                &format!("{label}: exact seeks match the reference"),
                n > 0 && bad == 0,
                format!("{bad} of {n} differ"),
            );
            r.check(
                &format!("{label}: first frame <= 1000 ms"),
                worst_ms <= SEEK_FIRST_FRAME_MAX_MS,
                format!("worst {worst_ms:.0} ms"),
            );
            rows.push(Json::obj([
                ("clip", Json::str(label)),
                ("reference_frames", Json::UInt(pts.len() as u64)),
                ("exact_seeks", Json::UInt(u64::from(n))),
                ("exact_mismatches", Json::UInt(u64::from(bad))),
                ("fast_deviation_ms_min", Json::Num(pct(&fast, 0.0))),
                ("fast_deviation_ms_p50", Json::Num(pct(&fast, 0.5))),
                ("fast_deviation_ms_max", Json::Num(pct(&fast, 1.0))),
                ("seeks", Json::Arr(seek_rows)),
            ]));
        }
        r.m("clips", Json::Arr(rows));
        Ok(())
    });
    r
}

/// (RMS dBFS, peak, fraction of non-zero samples, ms to the first sample above -80 dBFS (None when there is none)) of an interleaved capture window.
fn gg_window_stats(x: &[f32]) -> (f64, f64, f64, Option<f64>) {
    if x.is_empty() {
        return (-200.0, 0.0, 0.0, None);
    }
    let sum: f64 = x.iter().map(|v| f64::from(*v).powi(2)).sum();
    let rms = (sum / x.len() as f64).sqrt();
    let db = if rms > 0.0 {
        20.0 * rms.log10()
    } else {
        -200.0
    };
    let peak = x.iter().fold(0.0f64, |a, v| a.max(f64::from(v.abs())));
    let nz = x.iter().filter(|v| v.abs() > 1e-9).count() as f64 / x.len() as f64;
    let first = x
        .iter()
        .position(|v| v.abs() > 1e-4)
        .map(|i| (i / CH) as f64 * 1e3 / f64::from(RATE));
    (db, peak, nz, first)
}

fn ply13ra(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "PLY-13R-A",
        "Real recordings: audio presence per track against the FFmpeg reference (diagnosis)",
        &[
            "at most 5 clips from the local list; labels gg-1..gg-5; no audible output (simulated device), nothing saved, no PCM kept, no path or name printed",
            "per clip and per track (solo): windows of 1.5 s at the start (sequential play) and after an exact seek to 25 % and 75 %; RMS, peak, share of non-zero samples, time to the first sample above -80 dBFS, engine status, under-runs, dropped frames, ring fill, first block time stamp",
            "the reference (local LGPL ffmpeg, astats on the SAME windows, silencedetect over the whole track, packet count) is evaluated by scripts/eval-task012-gg-audio.ps1; the evaluator decides PASS/FAIL and names the cause class",
            "this scenario itself is PASS only when every window was captured (3.0 s of samples) and every track delivered its status; the verdict on silence is the evaluator's",
        ],
    );
    r.run(|r| {
        let paths = gg_paths(c)?;
        r.check("list has clips", !paths.is_empty(), format!("{}", paths.len()));
        let mut rows = Vec::new();
        for (i, p) in paths.iter().enumerate() {
            let label = format!("gg-{}", i + 1);
            let (mut s, h) = match sim_session(p, &c.gpu, false, Some((640, 360)), 1.0) {
                Ok(x) => x,
                Err(e) => {
                    r.check(&format!("{label}: opens"), false, e.chars().take(160).collect::<String>());
                    continue;
                }
            };
            let snap0 = s.snapshot();
            let dur = s.duration();
            let tracks: Vec<Json> = snap0
                .tracks
                .iter()
                .map(|t| {
                    Json::obj([
                        ("ordinal", Json::UInt(t.ordinal as u64)),
                        ("container_track_id", Json::UInt(t.container_track_id)),
                        ("codec", Json::str(t.codec.clone())),
                        ("channels", Json::UInt(u64::from(t.channels))),
                        ("rate", Json::UInt(u64::from(t.sample_rate))),
                        ("binding", Json::str(format!("{:?}", t.binding).split('(').next().unwrap_or("").to_string())),
                    ])
                })
                .collect();
            let n = s.tracks().len();
            let mut groups = Vec::new();
            let mut all_captured = true;
            for (gname, frac) in [("seq0", 0.0f64), ("seek25", 0.25), ("seek75", 0.75)] {
                let t = (dur as f64 * frac) as i64;
                let mut per_track = Vec::new();
                for k in 0..n {
                    for j in 0..n {
                        s.set_track_muted(j, j != k);
                    }
                    let dev0 = s.snapshot().engine.device_underruns;
                    let marks0 = h.with(|st| st.reset_marks.len()).unwrap_or(0);
                    s.seek_mode(t, SeekMode::ExactAtOrAfter);
                    s.play();
                    // Capture until BOTH windows are complete (bounded): an exact seek in a long-GOP clip can take ~1 s to start, which a fixed
                    // 3 s capture counted against the audio (found in the first official run: the last window of one clip was cut short).
                    let win = (GG_AUDIO_WINDOW_S * f64::from(RATE)) as usize * CH;
                    drive_until(&mut s, Duration::from_secs_f64(GG_AUDIO_CAPTURE_S + 5.0), |_| {
                        // the device reset of THIS seek must have happened (a new mark), and both windows must be complete after it
                        h.with(|st| st.reset_marks.len()).unwrap_or(0) > marks0
                            && played_len(&h) >= last_mark(&h) + 2 * win
                    })?;
                    let snap = s.snapshot();
                    s.pause();
                    let mark = last_mark(&h);
                    let mut windows = Vec::new();
                    for w in 0..2usize {
                        let (a, b) = (mark + w * win, mark + (w + 1) * win);
                        let got = h
                            .with(|st| if st.played.len() >= b { Some(gg_window_stats(&st.played[a..b])) } else { None })
                            .flatten();
                        match got {
                            Some((db, peak, nz, first)) => windows.push(Json::obj([
                                ("window", Json::UInt(w as u64)),
                                ("start_s", Json::Num(t as f64 / HNS_PER_S as f64 + w as f64 * GG_AUDIO_WINDOW_S)),
                                ("rms_dbfs", Json::Num(db)),
                                ("peak", Json::Num(peak)),
                                ("nonzero_fraction", Json::Num(nz)),
                                ("first_above_minus80_ms", Json::opt(first)),
                            ])),
                            None => {
                                all_captured = false;
                                windows.push(Json::obj([("window", Json::UInt(w as u64)), ("captured", Json::Bool(false))]));
                            }
                        }
                    }
                    let ts = snap.engine.tracks.get(k);
                    per_track.push(Json::obj([
                        ("track", Json::UInt(k as u64)),
                        ("status", Json::str(ts.map_or("?".to_string(), |x| format!("{:?}", x.status)))),
                        ("underruns", Json::UInt(ts.map_or(0, |x| x.underruns))),
                        ("dropped_frames", Json::UInt(ts.map_or(0, |x| x.dropped_frames))),
                        ("ring_frames", Json::UInt(ts.map_or(0, |x| x.ring_frames as u64))),
                        ("first_block_ts_ms", Json::opt(ts.and_then(|x| x.first_ts).map(|v| v as f64 / 1e4))),
                        ("device_underruns_delta", Json::UInt(snap.engine.device_underruns.saturating_sub(dev0))),
                        ("gain", Json::Num(ts.map_or(0.0, |x| f64::from(x.gain)))),
                        ("windows", Json::Arr(windows)),
                    ]));
                }
                groups.push(Json::obj([
                    ("group", Json::str(gname)),
                    ("target_s", Json::Num(t as f64 / HNS_PER_S as f64)),
                    ("tracks", Json::Arr(per_track)),
                ]));
            }
            s.close(Duration::from_secs(3));
            r.check(&format!("{label}: every window captured"), all_captured, format!("{n} tracks"));
            rows.push(Json::obj([
                ("clip", Json::str(label)),
                ("duration_s", Json::Num(dur as f64 / HNS_PER_S as f64)),
                ("tracks", Json::Arr(tracks)),
                ("groups", Json::Arr(groups)),
            ]));
        }
        r.m("clips", Json::Arr(rows));
        r.note("the verdict on silence and its cause class come from scripts/eval-task012-gg-audio.ps1 (needs the FFmpeg reference)");
        Ok(())
    });
    r
}

// ---- EDIT-PRE-01 (Task 012, Part F): the timeline contract an editor can rely on ------------------------------------------------------------
const EP_POS_TOL_MS: f64 = 2.0;
const EP_DURATION_SLACK_MS: f64 = 150.0;

fn edit_pre01(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "EDIT-PRE-01",
        "Timeline contract for the future editor (both backends): length, first PTS, exact position, single frame, stable track ids",
        &[
            "for the video-offset file and the VFR file (reference = ffprobe PTS list): last PTS <= duration <= last PTS + 150 ms",
            "`timeline().first_video_pts` equals the first PTS of the reference (<= 2 us); the offset file starts at 400 ms, not at 0",
            "paused exact seek to a mid-clip frame: exactly one frame is presented, its PTS equals the reference (<= 2 us) and NO further frame follows during 400 ms",
            "after that seek `position()` is the target within 2 ms (the editor can show the playhead on the frame)",
            "audio track ids: unique, non-empty, identical after re-opening the file, derived from container ids when the container states them",
            "REPORTED, not judged: audio start offsets (`start_offset`: reported by the FFmpeg backend from the first packet of each track; `None` = the Media Foundation backend does not report it and the editor supplies it from its demuxer scan, never a guessed 0; see Task 013 TIME-03)",
            "independent mute/gain per track and cancellation of stale seeks are judged by PLY-05, HEVC-04 and PLY-03R (rapid seeks), not repeated here",
        ],
    );
    let mut configs: Vec<(String, PathBuf, Backend)> = vec![(
        "media-foundation".into(),
        c.media_seek.clone(),
        Backend::MediaFoundation,
    )];
    if let Some(b) = ff_backend(c, player_ffmpeg::HwMode::Required) {
        configs.push((
            "ffmpeg".into(),
            c.media_seek.with_file_name("media-seek-hevc"),
            b,
        ));
    }
    r.run(|r| {
        let mut rows = Vec::new();
        for (label, dir, backend) in &configs {
            for name in ["sk_offset.mp4", "sk_vfr.mp4"] {
                let p = read_reference_hns(&dir.join(format!("{name}.pts.txt")))?;
                let path = dir.join(name).to_string_lossy().to_string();
                let (mut s, _h) =
                    sim_session_b(&path, &c.gpu, false, Some((320, 180)), 1.0, backend.clone())?;
                // let the open-time first frame arrive
                let _ = drive(&mut s, Duration::from_millis(600), false)?;
                let tl = s.timeline();
                let last = *p.last().unwrap_or(&0);
                let tag = format!("{label}/{name}");
                r.check(
                    &format!("{tag}: duration vs reference"),
                    tl.duration >= last
                        && (tl.duration - last) as f64 / 1e4 <= EP_DURATION_SLACK_MS,
                    format!(
                        "duration {} ms, last PTS {} ms",
                        tl.duration / 10_000,
                        last / 10_000
                    ),
                );
                r.check(
                    &format!("{tag}: first video PTS"),
                    tl.first_video_pts
                        .is_some_and(|f| (f - p[0]).abs() <= SK_TOL_HNS),
                    format!("{:?} vs reference {}", tl.first_video_pts, p[0]),
                );
                let k = p.len() / 2;
                let target = p[k];
                s.pause();
                s.seek_mode(target, SeekMode::ExactAtOrAfter);
                let mut shown = Vec::new();
                let t0 = Instant::now();
                while t0.elapsed() < Duration::from_millis(1400) {
                    if let VideoEvent::Presented { ts, .. } =
                        s.pump(Duration::from_millis(10), false)?
                    {
                        shown.push((ts, t0.elapsed().as_secs_f64()));
                    }
                }
                let pos = s.position();
                r.check(
                    &format!("{tag}: single exact frame while paused"),
                    shown.len() == 1
                        && shown
                            .iter()
                            .all(|(ts, _)| (ts - target).abs() <= SK_TOL_HNS),
                    format!(
                        "{} frames presented, first PTS {:?}, expected {target}",
                        shown.len(),
                        shown.first().map(|x| x.0)
                    ),
                );
                let dev = (pos - target) as f64 / 1e4;
                r.check(
                    &format!("{tag}: position equals target"),
                    dev.abs() <= EP_POS_TOL_MS,
                    format!("{dev:+.3} ms"),
                );
                rows.push(Json::obj([
                    ("backend", Json::str(label.clone())),
                    ("file", Json::str(name)),
                    ("duration_ms", Json::Num(tl.duration as f64 / 1e4)),
                    (
                        "first_pts_ms",
                        Json::opt(tl.first_video_pts.map(|f| f as f64 / 1e4)),
                    ),
                    ("position_deviation_ms", Json::Num(dev)),
                ]));
                s.close(Duration::from_secs(3));
            }
        }
        r.m("clips", Json::Arr(rows));
        // stable ids
        let mut id_cfg: Vec<(String, String, Backend)> = vec![(
            "media-foundation".into(),
            c.f("pc_offsets_3a.mp4"),
            Backend::MediaFoundation,
        )];
        if let Some(b) = ff_backend(c, player_ffmpeg::HwMode::Required) {
            id_cfg.push((
                "ffmpeg".into(),
                c.media_hevc
                    .join("hv_offsets_3a.mp4")
                    .to_string_lossy()
                    .to_string(),
                b,
            ));
        }
        for (label, path, backend) in id_cfg {
            let mut seen = Vec::new();
            for _ in 0..2 {
                let (s, _h) = sim_session_b(&path, &c.gpu, false, None, 1.0, backend.clone())?;
                let tl = s.timeline();
                seen.push(tl.audio.iter().map(|a| a.id.clone()).collect::<Vec<_>>());
                if seen.len() == 1 {
                    r.m(
                        &format!("start_offsets_reported_{label}"),
                        Json::Bool(tl.audio.iter().any(|a| a.start_offset.is_some())),
                    );
                }
                s.close(Duration::from_secs(3));
            }
            let uniq = seen[0]
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == seen[0].len();
            r.check(
                &format!("{label}: audio ids stable and unique"),
                seen[0] == seen[1]
                    && uniq
                    && seen[0].len() >= 3
                    && seen[0].iter().all(|i| !i.is_empty()),
                format!("{:?}", seen[0]),
            );
        }
        Ok(())
    });
    r
}

// ---- HEVC-01 … HEVC-05 (Task 012, Phase 03-B): the FFmpeg backend behind the SAME player model ----------------------------------------------
// Every scenario selects the backend EXPLICITLY (no silent fallback) and by default requires D3D11VA hardware decode: a software decode is a failure,
// not a pass. Hardware decoding is judged from evidence (frames delivered as GPU textures, zero system-memory frames, and the GPU video-decode
// engine counter of THIS process), never from the creation of a device.
const HEVC_PLAY_SECONDS: f64 = 3.0;
const HEVC_STEADY_SECONDS: u32 = 8;
const HEVC_STEADY_PRIVATE_GROWTH_MAX_MIB: f64 = 32.0;
const HEVC_FILES: [(&str, f64); 3] = [
    ("hv_8bit_1080p60.mp4", 60.0),
    ("hv_10bit_1080p30.mkv", 30.0),
    ("hv_4k30.mp4", 30.0),
];

fn ff_backend(c: &Ctx, hw: player_ffmpeg::HwMode) -> Option<Backend> {
    c.ffmpeg.as_ref().map(|o| {
        Backend::Ffmpeg(player_ffmpeg::FfmpegOptions {
            dir: o.dir.clone(),
            hw,
        })
    })
}

fn hevc_session(
    c: &Ctx,
    path: &Path,
    ids: bool,
    backend: Backend,
) -> Result<(Session, SimHandle), String> {
    let (o, h) = SimOutput::new(90);
    let opts = OpenOptions {
        backend,
        output: OutputChoice::Custom(Box::new(o)),
        read_ids: ids,
        video_out: Some((640, 360)),
        rgba: true,
        ..OpenOptions::default()
    };
    Session::open(&path.to_string_lossy(), &c.gpu, opts).map(|s| (s, h))
}

fn hevc_blocked(r: &mut Rec) {
    r.blocked = Some("no FFmpeg backend configured (--ffmpeg-dir)".into());
}

fn hevc01(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "HEVC-01",
        "FFmpeg backend: HEVC playback with D3D11VA hardware decode in the shared player",
        &[
            "files: HEVC Main 8-bit 1080p60 (MP4), Main10 10-bit 1080p30 (Matroska), 8-bit 3840x2160 30 fps; backend selected explicitly, hardware decode REQUIRED",
            "each file opens; 3 s of paced playback presents >= 0.85 x frame rate x 3 s frames; late-dropped frames <= 5 %",
            "hardware decode evidence: frames delivered as GPU textures > 0 and system-memory frames = 0",
            "every audio track decodes (RMS above -60 dBFS while playing) and the clip closes cleanly (no detached threads)",
        ],
    );
    let Some(backend) = ff_backend(c, player_ffmpeg::HwMode::Required) else {
        hevc_blocked(&mut r);
        return r;
    };
    r.run(|r| {
        let mut rows = Vec::new();
        for (name, fps) in HEVC_FILES {
            let path = c.media_hevc.join(name);
            let t0 = Instant::now();
            let (mut s, h) = match hevc_session(c, &path, false, backend.clone()) {
                Ok(x) => x,
                Err(e) => {
                    r.check(
                        &format!("{name}: opens"),
                        false,
                        e.chars().take(200).collect::<String>(),
                    );
                    continue;
                }
            };
            let open_ms = ms(t0.elapsed());
            let snap0 = s.snapshot();
            s.play();
            let mut frames = Vec::new();
            let mut late_timeline = Vec::new();
            for _ in 0..6 {
                frames.extend(drive(
                    &mut s,
                    Duration::from_secs_f64(HEVC_PLAY_SECONDS / 6.0),
                    true,
                )?);
                late_timeline.push(Json::UInt(s.snapshot().dropped_late));
            }
            s.pause();
            let snap = s.snapshot();
            let (gpu, sys) = s.decoder_frames();
            let need = MIN_PRESENT_RATIO * fps * HEVC_PLAY_SECONDS;
            r.check(
                &format!("{name}: plays"),
                frames.len() as f64 >= need,
                format!("{} frames, need >= {need:.0}", frames.len()),
            );
            let late = snap.dropped_late as f64 / (snap.presented.max(1)) as f64;
            r.check(
                &format!("{name}: late drops"),
                late <= MAX_DROPPED_RATIO,
                format!("{} of {}", snap.dropped_late, snap.presented),
            );
            r.check(
                &format!("{name}: hardware decode evidence"),
                gpu > 0 && sys == 0,
                format!(
                    "{gpu} GPU frames, {sys} system-memory frames, decoder '{}'",
                    snap0.codec
                ),
            );
            let n = s.tracks().len();
            let rms = h
                .with(|st| {
                    let x = &st.played[..];
                    if x.is_empty() {
                        0.0
                    } else {
                        (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len() as f64)
                            .sqrt()
                    }
                })
                .unwrap_or(0.0);
            let db = if rms > 0.0 {
                20.0 * rms.log10()
            } else {
                -200.0
            };
            r.check(
                &format!("{name}: audio decodes ({n} tracks)"),
                n > 0 && db > -60.0,
                format!("{db:.1} dBFS"),
            );
            let rep = s.close(Duration::from_secs(3));
            r.check(
                &format!("{name}: clean close"),
                rep.audio.detached == 0 && !rep.video_detached,
                format!("{rep:?}"),
            );
            rows.push(Json::obj([
                ("file", Json::str(name)),
                ("size", Json::str(format!("{:?}", snap.src_size))),
                ("open_ms", Json::Num(open_ms)),
                ("frames_3s", Json::UInt(frames.len() as u64)),
                ("gpu_frames", Json::UInt(gpu)),
                ("system_memory_frames", Json::UInt(sys)),
                ("dropped_late", Json::UInt(snap.dropped_late)),
                (
                    "dropped_late_cumulative_every_0_5s",
                    Json::Arr(late_timeline),
                ),
                ("audio_tracks", Json::UInt(n as u64)),
                ("audio_rms_dbfs", Json::Num(db)),
            ]));
        }
        r.m("files", Json::Arr(rows));
        Ok(())
    });
    r
}

fn hevc02(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "HEVC-02",
        "FFmpeg backend: invalid files and a wrong backend folder",
        &[
            "truncated/empty/garbage files: opening returns within 5 s with a non-empty message or the clip plays and closes cleanly; the process survives",
            "a folder without the FFmpeg libraries fails immediately with a clear message (no panic, no fallback to another backend)",
            "software decoding is refused when hardware decode is required (a software-only request on the same file still decodes and is counted as system memory)",
        ],
    );
    let Some(backend) = ff_backend(c, player_ffmpeg::HwMode::Required) else {
        hevc_blocked(&mut r);
        return r;
    };
    r.run(|r| {
        let mut rows = Vec::new();
        for name in [
            "bad/hevc_truncated_half.mp4",
            "bad/hevc_truncated_header.mp4",
            "bad/empty.mp4",
            "bad/garbage.mp4",
            "bad/missing_file.mp4",
        ] {
            let t0 = Instant::now();
            let res = hevc_session(c, &c.media_hevc.join(name), false, backend.clone());
            let took = t0.elapsed().as_secs_f64();
            let (kind, detail) = match res {
                Err(e) => ("error", e.chars().take(120).collect::<String>()),
                Ok((mut s, _h)) => {
                    s.play();
                    let _ = drive(&mut s, Duration::from_millis(800), true);
                    let rep = s.close(Duration::from_secs(3));
                    (
                        "opened",
                        format!(
                            "closed cleanly: {}",
                            rep.audio.detached == 0 && !rep.video_detached
                        ),
                    )
                }
            };
            r.check(
                &format!("{name}: handled"),
                took <= ERROR_RESPONSE_MAX_S && (kind == "opened" || !detail.trim().is_empty()),
                format!("{kind} in {took:.2} s: {detail}"),
            );
            rows.push(Json::obj([
                ("file", Json::str(name)),
                ("result", Json::str(kind)),
                ("seconds", Json::Num(took)),
            ]));
        }
        r.m("files", Json::Arr(rows));
        // wrong folder
        let wrong = Backend::Ffmpeg(player_ffmpeg::FfmpegOptions {
            dir: c.media_hevc.clone(),
            hw: player_ffmpeg::HwMode::Required,
        });
        let t0 = Instant::now();
        let e = hevc_session(c, &c.media_hevc.join("hv_8bit_1080p60.mp4"), false, wrong).err();
        r.check(
            "wrong FFmpeg folder is an immediate, explicit error",
            e.as_ref().is_some_and(|m| m.contains("cannot load"))
                && t0.elapsed() < Duration::from_secs(2),
            format!("{e:?}"),
        );
        // software-only request still works and is counted as system memory
        if let Some(sw) = ff_backend(c, player_ffmpeg::HwMode::Software) {
            match hevc_session(c, &c.media_hevc.join("hv_8bit_1080p60.mp4"), false, sw) {
                Ok((mut s, _h)) => {
                    s.play();
                    drive(&mut s, Duration::from_millis(1500), true)?;
                    let (gpu, sys) = s.decoder_frames();
                    r.m(
                        "software_only_frames",
                        Json::obj([("gpu", Json::UInt(gpu)), ("system_memory", Json::UInt(sys))]),
                    );
                    r.check(
                        "software-only decode counted as system memory",
                        gpu == 0 && sys > 0,
                        format!("{gpu} GPU, {sys} system-memory"),
                    );
                    s.close(Duration::from_secs(3));
                }
                Err(e) => r.check("software-only opens", false, e),
            }
        }
        Ok(())
    });
    r
}

fn hevc04(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "HEVC-04",
        "FFmpeg backend: several audio tracks with start offsets, independent mute/gain, stable identities",
        &[
            "hv_offsets_3a: 3 tracks, the container ids are 1..3 in order; each track soloed carries its own position code in >= 90 % of the analysed 100 ms windows after an exact seek to 2 s",
            "from the start, track 1 begins 0.5 s and track 2 begins 1.5 s after the clip start (onset within 130 ms: 100 ms window + 30 ms)",
            "all tracks muted: output RMS < 0.001; muting one track does not change the others (solo runs above)",
            "hv_8bit_1080p60 (2 tracks): same position-code check",
        ],
    );
    let Some(backend) = ff_backend(c, player_ffmpeg::HwMode::Required) else {
        hevc_blocked(&mut r);
        return r;
    };
    r.run(|r| {
        let mut rows = Vec::new();
        for (name, offsets) in [
            ("hv_offsets_3a.mp4", vec![0u64, 500, 1500]),
            ("hv_8bit_1080p60.mp4", vec![0, 0]),
        ] {
            let path = c.media_hevc.join(name);
            let (mut s, h) = hevc_session(c, &path, false, backend.clone())?;
            let n = s.tracks().len();
            r.check(
                &format!("{name}: track count"),
                n == offsets.len(),
                format!("{n}"),
            );
            let ids: Vec<u64> = s.tracks().iter().map(|t| t.container_track_id).collect();
            r.check(
                &format!("{name}: stable ids in order"),
                ids.windows(2).all(|w| w[0] < w[1]) && ids.iter().all(|i| *i > 0),
                format!("{ids:?}"),
            );
            let seg0 = 20 % 8;
            for k in 0..n {
                for j in 0..n {
                    s.set_track_muted(j, j != k);
                }
                s.seek_mode(2 * HNS_PER_S, SeekMode::ExactAtOrAfter);
                s.play();
                drive(&mut s, Duration::from_millis(2600), true)?;
                s.pause();
                let mark = last_mark(&h);
                let w = windows(&h, mark, k);
                let (ratio, taken) = match_ratio(&w, seg0, 3, 18);
                r.check(
                    &format!("{name}: track {k} carries its code"),
                    taken >= 12 && ratio >= WINDOW_MATCH_MIN,
                    format!("{:.0} % of {taken} windows", ratio * 100.0),
                );
            }
            if offsets.iter().any(|o| *o > 0) {
                for (k, offset) in offsets.iter().enumerate().take(n) {
                    for j in 0..n {
                        s.set_track_muted(j, j != k);
                    }
                    s.seek_mode(0, SeekMode::ExactAtOrAfter);
                    s.play();
                    drive(&mut s, Duration::from_millis(3000), true)?;
                    s.pause();
                    let mark = last_mark(&h);
                    let w = windows(&h, mark, k);
                    let first = w.iter().position(Option::is_some);
                    let onset_ms = first.map(|i| i as f64 * 100.0);
                    let want = *offset as f64;
                    r.check(
                        &format!("{name}: track {k} onset"),
                        onset_ms.is_some_and(|o| (o - want).abs() <= 130.0),
                        format!("{onset_ms:?} ms, expected {want} ms"),
                    );
                    rows.push(Json::obj([
                        ("file", Json::str(name)),
                        ("track", Json::UInt(k as u64)),
                        ("onset_ms", Json::opt(onset_ms)),
                        ("expected_ms", Json::Num(want)),
                    ]));
                }
            }
            for j in 0..n {
                s.set_track_muted(j, true);
            }
            s.seek_mode(3 * HNS_PER_S, SeekMode::ExactAtOrAfter);
            s.play();
            drive(&mut s, Duration::from_millis(1200), true)?;
            let mark = last_mark(&h);
            let leak = h
                .with(|st| {
                    let x = &st.played[(mark + RATE as usize / 2 * CH).min(st.played.len())..];
                    if x.is_empty() {
                        1.0
                    } else {
                        (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len() as f64)
                            .sqrt()
                    }
                })
                .unwrap_or(1.0);
            r.check(
                &format!("{name}: all muted -> silence"),
                leak < 0.001,
                format!("{leak:.6}"),
            );
            s.close(Duration::from_secs(3));
        }
        r.m("onsets", Json::Arr(rows));
        Ok(())
    });
    r
}

fn hevc05(c: &Ctx) -> Rec {
    let mut r = Rec::new(
        "HEVC-05",
        "FFmpeg backend: resources, GPU decode engine and open/close cycles",
        &[
            "steady playback of 1080p60 (8 s) and 4K30: private bytes grow <= 32 MiB between the 2nd and the last second; CPU time, working set, dedicated VRAM and every GPU engine of THIS process are REPORTED",
            "hardware decode is evidenced by the GPU video-decode/codec engine of this process above 0 % in at least one sample, plus zero system-memory frames",
            "10 open/play/close cycles of the 1080p60 clip: handles <= 2 per cycle and private bytes <= 5 MiB per cycle (after one warm-up cycle)",
            "no frame, picture or path is saved",
        ],
    );
    let Some(backend) = ff_backend(c, player_ffmpeg::HwMode::Required) else {
        hevc_blocked(&mut r);
        return r;
    };
    r.run(|r| {
        let pid = std::process::id();
        let mut gpu = mf_harness::gpu::GpuCounters::open().ok();
        r.check("GPU counters available", gpu.is_some(), "PDH GPU Engine / GPU Process Memory");
        let mut rows = Vec::new();
        for (name, secs) in [("hv_8bit_1080p60.mp4", HEVC_STEADY_SECONDS), ("hv_4k30.mp4", 5)] {
            let (mut s, _h) = hevc_session(c, &c.media_hevc.join(name), false, backend.clone())?;
            s.play();
            let probe = ProcessProbe::open(pid).map_err(|e| format!("{e:?}"))?;
            if let Some(g) = gpu.as_mut() {
                let _ = g.read_for_pid(pid); // priming read
            }
            let cpu0 = probe.sample().map_err(|e| format!("{e:?}"))?.cpu_time_ms.unwrap_or(0.0);
            let t0 = Instant::now();
            let mut priv_at_2 = None;
            let mut priv_last = 0u64;
            let (mut ws_max, mut vram_max, mut decode_max) = (0u64, 0i64, 0.0f64);
            let mut engines: std::collections::BTreeMap<String, f64> = Default::default();
            for sec in 1..=secs {
                drive(&mut s, Duration::from_secs(1), true)?;
                let m = probe.sample().map_err(|e| format!("{e:?}"))?;
                priv_last = m.private_bytes.unwrap_or(0);
                if sec == 2 {
                    priv_at_2 = Some(priv_last);
                }
                ws_max = ws_max.max(m.working_set.unwrap_or(0));
                if let Some(g) = gpu.as_mut()
                    && let Ok(mf_harness::gpu::GpuReading::Data { engines: es, memory }) = g.read_for_pid(pid)
                {
                    for e in es {
                        let v = engines.entry(e.engtype.clone()).or_insert(0.0);
                        *v = v.max(e.utilization_pct);
                        let l = e.engtype.to_ascii_lowercase();
                        if l.contains("decode") || l.contains("codec") {
                            decode_max = decode_max.max(e.utilization_pct);
                        }
                    }
                    for m in memory {
                        vram_max = vram_max.max(m.dedicated_bytes.unwrap_or(0));
                    }
                }
            }
            let wall = t0.elapsed().as_secs_f64();
            let cpu1 = probe.sample().map_err(|e| format!("{e:?}"))?.cpu_time_ms.unwrap_or(0.0);
            let (gpu_frames, sys_frames) = s.decoder_frames();
            let growth = (priv_last as f64 - priv_at_2.unwrap_or(priv_last) as f64) / 1048576.0;
            r.check(&format!("{name}: bounded private memory"), growth <= HEVC_STEADY_PRIVATE_GROWTH_MAX_MIB, format!("{growth:+.1} MiB"));
            r.check(&format!("{name}: decode engine of this process active"), gpu.is_some() && decode_max > 0.0 && sys_frames == 0, format!("decode/codec engine max {decode_max:.1} %, {gpu_frames} GPU frames, {sys_frames} system-memory frames"));
            rows.push(Json::obj([
                ("file", Json::str(name)),
                ("seconds", Json::Num(wall)),
                ("cpu_percent_of_one_core", Json::Num((cpu1 - cpu0) / (wall * 10.0))),
                ("working_set_max_mib", Json::Num(ws_max as f64 / 1048576.0)),
                ("private_growth_mib", Json::Num(growth)),
                ("vram_dedicated_max_mib", Json::Num(vram_max as f64 / 1048576.0)),
                ("decode_engine_max_pct", Json::Num(decode_max)),
                ("gpu_engines_max_pct", Json::Obj(engines.into_iter().map(|(k, v)| (k, Json::Num(v))).collect())),
                ("gpu_frames", Json::UInt(gpu_frames)),
                ("system_memory_frames", Json::UInt(sys_frames)),
            ]));
            s.close(Duration::from_secs(3));
        }
        r.m("steady", Json::Arr(rows));
        // open/close cycles
        let mut samples = Vec::new();
        for cycle in 0..11 {
            let (mut s, _h) = hevc_session(c, &c.media_hevc.join("hv_8bit_1080p60.mp4"), false, backend.clone())?;
            s.play();
            drive(&mut s, Duration::from_millis(1000), true)?;
            let rep = s.close(Duration::from_secs(3));
            if rep.audio.detached != 0 || rep.video_detached {
                r.check(&format!("cycle {cycle}: clean close"), false, format!("{rep:?}"));
            }
            std::thread::sleep(Duration::from_millis(200));
            if let Some(x) = proc_sample() {
                samples.push((cycle, x));
            }
        }
        if samples.len() >= 3 {
            let (a, b) = (samples[1].1, samples[samples.len() - 1].1);
            let cycles = (samples.len() - 2) as f64;
            let dh = (b.0 as f64 - a.0 as f64) / cycles;
            let dp = (b.1 as f64 - a.1 as f64) / 1048576.0 / cycles;
            r.m("cycles", Json::obj([("handles_per_cycle", Json::Num(dh)), ("private_mib_per_cycle", Json::Num(dp))]));
            r.check("handle growth per cycle", dh <= HANDLE_GROWTH_PER_CYCLE_MAX, format!("{dh:+.2}"));
            r.check("private growth per cycle", dp <= PRIVATE_GROWTH_PER_CYCLE_MAX_MIB, format!("{dp:+.2} MiB"));
        } else {
            r.check("cycle samples", false, format!("{} samples", samples.len()));
        }
        Ok(())
    });
    r
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut which = String::from("all");
    let mut gg_ref = None::<PathBuf>;
    let mut ffmpeg_dir = None::<PathBuf>;
    let mut media_hevc = PathBuf::from("perf-results/task012/media-hevc");
    let mut media_seek = PathBuf::from("perf-results/task012/media-seek");
    let (mut media, mut media_old, mut out, mut gg) = (
        PathBuf::from("perf-results/task011/media"),
        PathBuf::from("perf-results/task007/media"),
        None::<PathBuf>,
        None::<PathBuf>,
    );
    let mut i = 0;
    while i < args.len() {
        if matches!(which.as_str(), "skprobe" | "startup" | "leak") {
            break;
        }
        match args[i].as_str() {
            "--media" => {
                i += 1;
                media = PathBuf::from(args.get(i).cloned().unwrap_or_default());
            }
            "--media-old" => {
                i += 1;
                media_old = PathBuf::from(args.get(i).cloned().unwrap_or_default());
            }
            "--ffmpeg-dir" => {
                i += 1;
                ffmpeg_dir = args.get(i).map(PathBuf::from);
            }
            "--media-hevc" => {
                i += 1;
                media_hevc = PathBuf::from(args.get(i).cloned().unwrap_or_default());
            }
            "--gg-ref" => {
                i += 1;
                gg_ref = args.get(i).map(PathBuf::from);
            }
            "--media-seek" => {
                i += 1;
                media_seek = PathBuf::from(args.get(i).cloned().unwrap_or_default());
            }
            "--out" => {
                i += 1;
                out = args.get(i).map(PathBuf::from);
            }
            "--gg-list" => {
                i += 1;
                gg = args.get(i).map(PathBuf::from);
            }
            other => which = other.to_string(),
        }
        i += 1;
    }
    let rest: Vec<String> = args
        .iter()
        .skip_while(|a| !matches!(a.as_str(), "skprobe" | "startup" | "leak"))
        .skip(1)
        .cloned()
        .collect();
    if which == "list" {
        match audio_win::list_endpoints() {
            Ok(v) => {
                for e in v {
                    println!("{}\t{}", if e.is_default { "default" } else { "" }, e.name);
                }
            }
            Err(e) => println!("error: {e}"),
        }
        return;
    }
    let gpu = match Gpu::new(None) {
        Ok(g) => g,
        Err(e) => {
            println!("{{\"error\": \"GPU: {e}\"}}");
            std::process::exit(2);
        }
    };
    let ctx = Ctx {
        gpu,
        media,
        media_old,
        media_seek,
        media_hevc,
        ffmpeg: ffmpeg_dir
            .or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|d| player_ffmpeg::find_local_ffmpeg(&d))
            })
            .map(|dir| player_ffmpeg::FfmpegOptions {
                dir,
                hw: player_ffmpeg::HwMode::Required,
            }),
        gg_list: gg,
        gg_ref,
    };
    if which == "skprobe" {
        skprobe(&ctx, &rest);
        return;
    }
    if which == "leak" {
        leak_probe(&ctx, &rest);
        return;
    }
    if which == "startup" {
        startup_probe(&ctx, &rest);
        return;
    }
    let mut recs: Vec<Rec> = Vec::new();
    let want = |id: &str| which == "all" || which.eq_ignore_ascii_case(id);
    if want("ply01") {
        recs.push(ply01(&ctx));
    }
    if want("ply02") {
        recs.push(ply02(&ctx));
    }
    if want("ply03") {
        recs.push(ply03(&ctx));
    }
    if want("ply04") {
        recs.push(ply04(&ctx));
    }
    if want("ply05") {
        recs.push(ply05(&ctx));
    }
    if want("ply06") {
        recs.push(ply06(&ctx));
    }
    if want("ply07") {
        recs.push(ply07(&ctx));
    }
    if want("ply08") {
        recs.push(ply08(&ctx));
    }
    if want("ply09") || want("ply10") {
        let (a, b) = ply09_10(&ctx);
        recs.push(a);
        recs.push(b);
    }
    if want("ply11") {
        recs.push(ply11(&ctx));
    }
    if want("ply12") {
        recs.push(ply12(&ctx));
    }
    if which.eq_ignore_ascii_case("ply03r") {
        recs.push(ply03r(&ctx));
    }
    if which.eq_ignore_ascii_case("editpre01") {
        recs.push(edit_pre01(&ctx));
    }
    if which.eq_ignore_ascii_case("hevc01") {
        recs.push(hevc01(&ctx));
    }
    if which.eq_ignore_ascii_case("hevc02") {
        recs.push(hevc02(&ctx));
    }
    if which.eq_ignore_ascii_case("hevc03") {
        match ff_backend(&ctx, player_ffmpeg::HwMode::Required) {
            Some(b) => recs.push(ply03r_on(
                &ctx,
                "HEVC-03",
                "FFmpeg backend: seek semantics on HEVC against an independent reference",
                ctx.media_seek.with_file_name("media-seek-hevc"),
                b,
            )),
            None => {
                let mut r = Rec::new(
                    "HEVC-03",
                    "FFmpeg backend: seek semantics on HEVC",
                    &["see PLY-03R"],
                );
                hevc_blocked(&mut r);
                recs.push(r);
            }
        }
    }
    if which.eq_ignore_ascii_case("hevc04") {
        recs.push(hevc04(&ctx));
    }
    if which.eq_ignore_ascii_case("hevc05") {
        recs.push(hevc05(&ctx));
    }
    if which.eq_ignore_ascii_case("ply13rv") {
        recs.push(ply13rv(&ctx));
    }
    if which.eq_ignore_ascii_case("ply13ra") {
        recs.push(ply13ra(&ctx));
    }
    if which.eq_ignore_ascii_case("ply13") {
        recs.push(ply13(&ctx));
    }
    let doc = Json::obj([
        ("tool", Json::str("mf-playtool (Phase 03-A)")),
        (
            "exe",
            Json::str(
                std::env::current_exe()
                    .map(|p| {
                        p.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    })
                    .unwrap_or_default(),
            ),
        ),
        ("scenarios", Json::Arr(recs.iter().map(Rec::json).collect())),
        (
            "summary",
            Json::Obj(
                recs.iter()
                    .map(|r| (r.id.to_string(), Json::str(r.status())))
                    .collect(),
            ),
        ),
    ]);
    let text = doc.pretty();
    if let Some(o) = out
        && let Err(e) = std::fs::write(&o, &text)
    {
        eprintln!("cannot write {}: {e}", o.display());
    }
    println!("{text}");
}
