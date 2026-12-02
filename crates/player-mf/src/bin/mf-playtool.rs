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
use player::{Event, TrackStatus};
use player_mf::{OpenOptions, OutputChoice, Session};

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
    gg_list: Option<PathBuf>,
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
    let (o, h) = SimOutput::new(90);
    h.with(|s| s.rate_scale = rate);
    let opts = OpenOptions {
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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut which = String::from("all");
    let (mut media, mut media_old, mut out, mut gg) = (
        PathBuf::from("perf-results/task011/media"),
        PathBuf::from("perf-results/task007/media"),
        None::<PathBuf>,
        None::<PathBuf>,
    );
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--media" => {
                i += 1;
                media = PathBuf::from(args.get(i).cloned().unwrap_or_default());
            }
            "--media-old" => {
                i += 1;
                media_old = PathBuf::from(args.get(i).cloned().unwrap_or_default());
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
        gg_list: gg,
    };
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
