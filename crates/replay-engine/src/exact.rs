//! The exact Save Clip (Task 050): the clip of `[T - X, T)` made from verified buffer fragments by the plan of [`crate::plan`].
//!
//! * [`ExportStrategy::Exact`]: whole fragments are copied; the (at most two) fragments that hold a boundary are decoded and the pictures inside the range
//!   are encoded again with a new IDR at the cut; the audio of every track is decoded from the fragments, cut to the exact samples and encoded once, so there
//!   is no seam; the video and the audio are then joined without re-encoding. No picture or sound outside the range is hidden in the file.
//! * [`ExportStrategy::FullReencode`]: one process decodes and encodes everything (the exact reference of the measurements).
//!
//! Every step is a supervised FFmpeg process with a bounded wait; every temporary file is removed on every path.

use crate::export::{publish, unique_stem, verify};
use crate::isobmff::{self, parse_init};
use crate::plan::{AudioPlan, FragMeta, Piece, Plan, make_plan};
use crate::session::{Inner, SegFile, lock, log_call};
use crate::types::{AudioMode, Cause, ExportStrategy, SaveMarks, SaveReport, StageRecord};
use replay_buffer::{SaveId, SessionId, Us};
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// One piece of the byte stream that is fed to a process.
pub(crate) enum Feed {
    Bytes(Vec<u8>),
    /// A fragment file; when `retime` is set its decode time and track id are rewritten in memory (the file on disk is never touched).
    Fragment {
        path: PathBuf,
        retime: Option<(u32, u64)>,
        /// The track whose track fragment is rewritten (`None`: the only one).
        select: Option<u32>,
        /// The checksum the watcher recorded (`None`: not checked): other bytes are a damaged or replaced file.
        hash: Option<u64>,
        /// Feed only the track fragments of these tracks (the checksum is still verified over the WHOLE file first).
        only: Option<Vec<u32>>,
    },
}

/// Where the processes of one save write their cost record (Task 052).
pub(crate) struct StageSink {
    pub save: u64,
    pub session: u64,
    pub accepted_at: Instant,
    pub records: Mutex<Vec<StageRecord>>,
}

impl StageSink {
    pub(crate) fn new(save: u64, session: u64, accepted_at: Instant) -> Self {
        Self {
            save,
            session,
            accepted_at,
            records: Mutex::new(Vec::new()),
        }
    }
    pub(crate) fn push(&self, r: StageRecord) {
        lock_plain(&self.records).push(r);
    }
    pub(crate) fn take(&self) -> Vec<StageRecord> {
        std::mem::take(&mut *lock_plain(&self.records))
    }
}

fn lock_plain<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Removes its files when dropped (every path of an export, success or not).
struct TempFiles(Vec<PathBuf>);

impl Drop for TempFiles {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = fs::remove_file(p);
        }
    }
}

/// Starts one supervised FFmpeg process, feeds it, waits for it with a bound and returns its error text on failure.
pub(crate) fn run_ffmpeg(
    inner: &Inner,
    tag: &str,
    args: &[OsString],
    feeds: Vec<Feed>,
    timeout: Duration,
    sink: &StageSink,
) -> Result<(), String> {
    log_call(&inner.cfg, &inner.calls, tag);
    let started = Instant::now();
    let started_ms = sink.accepted_at.elapsed().as_millis() as u64;
    let job = proc_job::Job::new_kill_on_close().map_err(|e| format!("job-object-{e}"))?;
    let mut cmd = Command::new(&inner.cfg.ffmpeg);
    cmd.args(args)
        .stdin(if feeds.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = proc_job::spawn_in_job(&job, &mut cmd)?;
    let pid = child.id();
    let stdin = child.stdin.take();
    let mut stderr = child.stderr.take();
    let err_reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(e) = stderr.as_mut() {
            let _ = e.take(6000).read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).to_string()
    });
    let cancel = &inner.cancel_exports;
    // the feeder and the supervision run side by side: a process that stops reading would block the feeder's write for ever, so the deadline and the
    // cancellation are enforced while it writes; killing the process breaks the pipe and ends the write
    let (feed_result, status) = std::thread::scope(|sc| {
        let feeder = sc.spawn(move || -> (Result<(), String>, u64, u64, u64) {
            let (mut fed, mut prepare, mut blocked) = (0u64, 0u64, 0u64);
            let Some(mut w) = stdin else {
                return (Ok(()), fed, prepare, blocked);
            };
            for f in feeds {
                if cancel.load(Ordering::SeqCst) {
                    return (Err("cancelled-by-stop".into()), fed, prepare, blocked);
                }
                let t0 = Instant::now();
                let bytes: Vec<u8> = match f {
                    Feed::Bytes(b) => b,
                    Feed::Fragment {
                        path,
                        retime,
                        select,
                        hash,
                        only,
                    } => {
                        let mut b = match fs::read(&path) {
                            Ok(b) => b,
                            Err(e) => {
                                return (Err(format!("fragment-read: {e}")), fed, prepare, blocked);
                            }
                        };
                        if hash.is_some_and(|h| isobmff::fnv1a(&b) != h) {
                            return (
                                Err("fragment-changed: the bytes differ from what was verified"
                                    .into()),
                                fed,
                                prepare,
                                blocked,
                            );
                        }
                        if let Some(keep) = &only {
                            b = match isobmff::extract_tracks(&b, keep) {
                                Ok(x) => x,
                                Err(e) => {
                                    return (Err(format!("extract: {e}")), fed, prepare, blocked);
                                }
                            };
                        }
                        if let Some((id, base)) = retime
                            && let Err(e) = isobmff::retime_fragment(&mut b, select, id, base)
                        {
                            return (Err(format!("retime: {e}")), fed, prepare, blocked);
                        }
                        b
                    }
                };
                prepare += t0.elapsed().as_millis() as u64;
                let t1 = Instant::now();
                let r = w.write_all(&bytes);
                blocked += t1.elapsed().as_millis() as u64;
                fed += bytes.len() as u64;
                // a process that stopped reading (it failed) is reported by its exit status below; the broken pipe is not the cause
                if r.is_err() {
                    return (Ok(()), fed, prepare, blocked);
                }
            }
            // `w` is dropped here: the process sees the end of its input
            (Ok(()), fed, prepare, blocked)
        });
        let limit = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if Instant::now() < limit && !cancel.load(Ordering::SeqCst) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => {
                    job.terminate(1);
                    let _ = child.wait();
                    break None;
                }
            }
        };
        (
            feeder
                .join()
                .unwrap_or((Err("feeder-panicked".into()), 0, 0, 0)),
            status,
        )
    });
    let (feed_result, fed_bytes, feed_prepare_ms, feed_blocked_ms) = feed_result;
    let err = err_reader.join().unwrap_or_default();
    // the cost of every process is kept: wall time, CPU and I/O as the operating system accounted them (the job is still open here)
    let acct = job.accounting().unwrap_or_default();
    let ok = feed_result.is_ok() && status.is_some_and(|s| s.success());
    sink.push(StageRecord {
        save: sink.save,
        session: sink.session,
        tag: tag.to_string(),
        pid,
        started_ms,
        wall_ms: started.elapsed().as_millis() as u64,
        cpu_user_ms: acct.user_ms,
        cpu_kernel_ms: acct.kernel_ms,
        read_bytes: acct.read_bytes,
        write_bytes: acct.write_bytes,
        fed_bytes,
        feed_prepare_ms,
        feed_blocked_ms,
        ok,
    });
    lock(&inner.shared).event(format!("stage {tag} {} ms", started.elapsed().as_millis()));
    feed_result?;
    match status {
        Some(s) if s.success() => Ok(()),
        Some(s) => Err(format!(
            "{tag}-exit-{}: {}",
            s.code().unwrap_or(-1),
            err.trim()
        )),
        None => Err(format!("{tag}-timeout-or-cancelled")),
    }
}

fn safe_title(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The encoder arguments of the session (same codec, rate control, colour tags and GOP), so that a re-encoded boundary has the same decoder configuration.
fn encoder_args(inner: &Inner, key_frames: &str) -> Vec<String> {
    let cfg = &inner.cfg;
    let kbps = cfg.video_kbps.max(100);
    let mut a: Vec<String> = vec!["-c:v".into(), cfg.encoder.codec().into()];
    match cfg.encoder {
        crate::types::EncoderKind::Nvenc => {
            a.extend(["-preset", "p4", "-rc", "cbr", "-bf", "0"].map(String::from));
        }
        crate::types::EncoderKind::OpenH264 => {
            a.extend(["-rc_mode", "bitrate"].map(String::from));
        }
    }
    a.extend([
        "-b:v".to_string(),
        format!("{kbps}k"),
        "-maxrate".to_string(),
        format!("{}k", kbps + kbps / 10),
        "-bufsize".to_string(),
        format!("{kbps}k"),
        "-colorspace".to_string(),
        "bt709".to_string(),
        "-color_primaries".to_string(),
        "bt709".to_string(),
        "-color_trc".to_string(),
        "bt709".to_string(),
        "-color_range".to_string(),
        "tv".to_string(),
        "-g".to_string(),
        (cfg.fps * cfg.fragment_seconds).to_string(),
        "-forced-idr".to_string(),
        "1".to_string(),
        "-force_key_frames".to_string(),
        key_frames.to_string(),
    ]);
    a
}

fn os(v: Vec<String>) -> Vec<OsString> {
    v.into_iter().map(OsString::from).collect()
}

fn base_args() -> Vec<String> {
    ["-hide_banner", "-nostdin", "-loglevel", "error"]
        .map(String::from)
        .to_vec()
}

/// The filter graph part that cuts every audio track to `[start, end)` decoded samples and restarts its time at zero.
fn audio_filters(tracks: usize, a: &AudioPlan) -> String {
    (0..tracks)
        .map(|i| {
            format!(
                "[0:a:{i}]atrim=start_sample={}:end_sample={},asetpts=N/48000/TB[a{i}]",
                a.trim_start, a.trim_end
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn audio_encoder_args(inner: &Inner) -> Vec<String> {
    let mut a: Vec<String> = ["-c:a", "aac", "-b:a", "128k", "-ar", "48000", "-ac", "2"]
        .map(String::from)
        .to_vec();
    for (i, name) in inner.cfg.tracks.iter().enumerate() {
        let safe = safe_title(name);
        a.extend([
            format!("-metadata:s:a:{i}"),
            format!("title={safe}"),
            format!("-metadata:s:a:{i}"),
            format!("handler_name=mf-track-{safe}"),
        ]);
    }
    a
}

/// What `run_export` needs from the exact path.
pub(crate) struct ExactInput<'a> {
    pub inner: &'a Inner,
    pub id: SaveId,
    pub session: SessionId,
    pub t: Us,
    pub x: Us,
    pub accepted_at: Instant,
    pub out_dir: &'a Path,
    /// The window the model resolved, `[lo, hi)`, and the facts of the ticket.
    pub lo: Us,
    pub hi: Us,
    pub ticket_complete: bool,
    pub head_shortfall: Us,
    pub tail_shortfall: Us,
    /// What `run_export` already knows about the timing of this save (pinned, started, tail ready).
    pub marks: SaveMarks,
    /// The audio mode fixed at the acceptance of the command.
    pub mode: AudioMode,
}

fn metas(frags: &[SegFile]) -> Vec<FragMeta> {
    frags
        .iter()
        .map(|f| FragMeta {
            slot0: f.slot0,
            frames: f.frames,
            audio_sample0: f.audio_sample0,
            audio_samples: f.audio_samples,
        })
        .collect()
}

pub(crate) fn export_exact(inp: &ExactInput<'_>, strategy: ExportStrategy) -> SaveReport {
    let inner = inp.inner;
    let sink = StageSink::new(inp.id.0, inp.session.0, inp.accepted_at);
    let marks = std::cell::RefCell::new(inp.marks.clone());
    let mode = inp.mode;
    let ms = |at: Instant| at.saturating_duration_since(inp.accepted_at).as_millis() as u64;
    let fail = |why: String, processes: u32| {
        let mut r = crate::export::failed(inp.id, inp.session, inp.t, inp.x, inp.accepted_at, why);
        r.strategy = strategy;
        r.processes = processes;
        r.stages = sink.take();
        r.marks = marks.borrow().clone();
        r.audio_mode = Some(mode);
        r
    };
    // the fragments: every verified one, ordered by picture number
    let (init, mut all): (Vec<u8>, Vec<SegFile>) = {
        let g = lock(&inner.shared);
        let Some((init, _)) = g.init.clone() else {
            return fail("init-missing".into(), 0);
        };
        let mut v: Vec<SegFile> = g.segs.values().cloned().collect();
        v.sort_by_key(|s| s.slot0);
        (init, v)
    };
    let info = match parse_init(&init) {
        Ok(i) => i,
        Err(e) => return fail(format!("init: {e}"), 0),
    };
    let Some(video) = info.video().cloned() else {
        return fail("init-without-video".into(), 0);
    };
    let fps = u64::from(inner.cfg.fps);
    let tpf = u64::from(video.timescale) / fps.max(1);
    if tpf == 0 {
        return fail("video-time-scale".into(), 0);
    }
    // contiguous run that holds the window (plan needs contiguity inside the window only)
    let plan: Plan = match make_plan(inp.lo, inp.hi, fps, 48_000, &metas(&all)) {
        Ok(p) => p,
        Err(e) => return fail(format!("plan: {e}"), 0),
    };
    // the fragments of the audio decode may start before / end after the picture fragments
    let a = plan.audio.clone();
    all.truncate(a.last.max(plan.pieces.last().map_or(0, |p| p.0)) + 1);
    let used: Vec<&SegFile> = all[a.first.min(plan.pieces[0].0)..].iter().collect();
    // sizes must still be what the watcher verified
    for f in &used {
        match fs::metadata(&f.path) {
            Ok(m) if m.len() == f.bytes => {}
            _ => return fail("fragment-changed-or-missing".into(), 0),
        }
    }
    // the disk quota of exports. The output is a copy of the fragments' video and audio (the join rewrites every byte of them) plus the re-encoded boundary
    // pieces and the audio parts: measured at 1.05 x the fragments (Task 052, series A: 724 MB of fragments -> 760 MB written). Task 051 reserved only an
    // eighth of the fragments, so two 300 s exports reserved about 320 MB while writing about 1.5 GB (Task 054, L-345).
    let need: u64 = used.iter().map(|f| f.bytes).sum::<u64>() + 64 * 1024 * 1024;
    let reserved = {
        let mut g = lock(&inner.shared);
        if g.export_bytes_in_progress + need > inner.cfg.export_budget_bytes {
            return fail("export-quota".into(), 0);
        }
        g.export_bytes_in_progress += need;
        need
    };
    struct Reserve<'a>(&'a Inner, u64);
    impl Drop for Reserve<'_> {
        fn drop(&mut self) {
            let mut g = lock(&self.0.shared);
            g.export_bytes_in_progress = g.export_bytes_in_progress.saturating_sub(self.1);
        }
    }
    let _reserve = Reserve(inner, reserved);
    marks.borrow_mut().planned_ms = Some(ms(Instant::now()));

    let stem = unique_stem(inp.out_dir);
    let part = inp
        .out_dir
        .join(format!(".{stem}.mf-tmp-{}.part", inp.id.0));
    let mut temps = TempFiles(vec![part.clone()]);
    if let Err(e) = fs::create_dir_all(inp.out_dir) {
        return fail(format!("output-folder: {e}"), 0);
    }
    let exported_at = Instant::now();
    let mut processes = 0u32;
    let result = match strategy {
        ExportStrategy::FullReencode => {
            full_reencode(inner, &init, &used, &plan, &part, &mut processes, &sink)
        }
        _ => boundary(
            inner,
            &init,
            &video,
            tpf,
            &all,
            &plan,
            &part,
            inp,
            &stem,
            &mut temps,
            &mut processes,
            &sink,
            mode,
        ),
    };
    if let Err(e) = result {
        return fail(e, processes);
    }
    marks.borrow_mut().processed_ms = Some(ms(Instant::now()));
    let expect_video = plan.last_slot - plan.first_slot + 1;
    processes += 1;
    if let Err(e) = verify(inner, &part, expect_video, Some(&sink)) {
        return fail(e, processes);
    }
    let (path, bytes) = match publish(&part, inp.out_dir, &stem) {
        Ok(p) => p,
        Err(e) => return fail(e, processes),
    };
    marks.borrow_mut().published_ms = Some(ms(Instant::now()));
    // the intermediate files and the `.part` are removed when `temps` drops (publish has already given the clip its final name)
    let tail = inp.tail_shortfall;
    let cause = if tail > 0 || plan.audio.tail_missing > 0 {
        Cause::TailNotArrived
    } else if inp.head_shortfall > 0 {
        Cause::HistoryShort
    } else {
        Cause::None
    };
    let complete = inp.ticket_complete && plan.audio.tail_missing == 0;
    SaveReport {
        id: inp.id,
        session: inp.session,
        t_us: inp.t,
        x_us: inp.x,
        clip_from_us: plan.first_slot * 1_000_000 / fps,
        clip_to_us: (plan.last_slot + 1) * 1_000_000 / fps,
        fragments: plan.pieces.len(),
        video_samples: expect_video,
        path: Some(path),
        bytes,
        complete,
        cause: if complete { Cause::None } else { cause },
        ready_ms: inp.accepted_at.elapsed().as_millis() as u64,
        failure: None,
        strategy,
        first_slot: Some(plan.first_slot),
        last_slot: Some(plan.last_slot),
        audio_true: Some((plan.audio.true_start, plan.audio.true_end)),
        audio_preroll: plan.audio.preroll,
        audio_tail_missing: plan.audio.tail_missing,
        export_ms: exported_at.elapsed().as_millis() as u64,
        processes,
        stages: sink.take(),
        marks: marks.borrow().clone(),
        audio_mode: Some(mode),
    }
}

/// One process: everything re-encoded (the exact reference).
fn full_reencode(
    inner: &Inner,
    init: &[u8],
    used: &[&SegFile],
    plan: &Plan,
    part: &Path,
    processes: &mut u32,
    sink: &StageSink,
) -> Result<(), String> {
    let tracks = inner.cfg.tracks.len();
    // the decoded pictures are counted from the first picture of the first fragment that is fed
    let first_feed_slot = used[0].slot0;
    // the audio decode starts at plan.audio.first; the picture fragments start later or at the same fragment
    let from = plan.first_slot - first_feed_slot;
    let to = plan.last_slot - first_feed_slot;
    let mut g = format!(
        "[0:v:0]select='between(n,{from},{to})',setpts=N/({}*TB),format=yuv420p[v]",
        inner.cfg.fps
    );
    if tracks > 0 {
        g.push(';');
        g.push_str(&audio_filters(tracks, &plan.audio));
    }
    let mut a = base_args();
    a.extend(["-f", "mp4", "-i", "pipe:0", "-filter_complex"].map(String::from));
    a.push(g);
    a.extend(["-map", "[v]"].map(String::from));
    for i in 0..tracks {
        a.extend(["-map".to_string(), format!("[a{i}]")]);
    }
    a.extend(["-fps_mode", "passthrough"].map(String::from));
    a.extend(encoder_args(
        inner,
        &format!("expr:gte(t,n_forced*{})", inner.cfg.fragment_seconds),
    ));
    a.extend(audio_encoder_args(inner));
    a.extend(["-movflags", "+faststart", "-f", "mp4", "-y"].map(String::from));
    let mut args = os(a);
    args.push(part.into());
    // the priming of the audio is part of the decoded samples the plan counts: no edit list may drop it
    let mut feeds = vec![Feed::Bytes(strip_edit_lists(init))];
    feeds.extend(used.iter().map(|f| Feed::Fragment {
        path: f.path.clone(),
        retime: None,
        select: None,
        hash: Some(f.hash),
        only: None,
    }));
    *processes += 1;
    run_ffmpeg(
        inner,
        "export-full",
        &args,
        feeds,
        Duration::from_secs(900),
        sink,
    )
}

/// The filter graph part that cuts the audio tracks in `input_tracks` (indexes among the audio streams) to `[start, end)` decoded samples and restarts their
/// time at zero; the j-th selected track comes out as `[a{j}]`.
fn audio_filters_sel(input_tracks: &[usize], a: &AudioPlan) -> String {
    input_tracks
        .iter()
        .enumerate()
        .map(|(j, i)| {
            format!(
                "[0:a:{i}]atrim=start_sample={}:end_sample={},asetpts=N/48000/TB[a{j}]",
                a.trim_start, a.trim_end
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// The AAC encoder arguments for the selected tracks (output j carries the name of track `input_tracks[j]`).
fn audio_encoder_args_sel(inner: &Inner, input_tracks: &[usize]) -> Vec<String> {
    let mut a: Vec<String> = ["-c:a", "aac", "-b:a", "128k", "-ar", "48000", "-ac", "2"]
        .map(String::from)
        .to_vec();
    for (j, i) in input_tracks.iter().enumerate() {
        let safe = safe_title(inner.cfg.tracks.get(*i).map_or("", String::as_str));
        a.extend([
            format!("-metadata:s:a:{j}"),
            format!("title={safe}"),
            format!("-metadata:s:a:{j}"),
            format!("handler_name=mf-track-{safe}"),
        ]);
    }
    a
}

/// One audio process for the tracks in `group`: decodes them from the fragments `all[plan.audio.first..=plan.audio.last]`, cuts them to the exact samples and
/// encodes them once into `out`. With `audio_feed` only the track fragments of the group are fed to the process (the checksum is still checked on the whole file).
#[allow(clippy::too_many_arguments)]
fn audio_process(
    inner: &Inner,
    init: &[u8],
    all: &[SegFile],
    plan: &Plan,
    group: &[usize],
    track_ids: &[u32],
    audio_feed: bool,
    out: &Path,
    tag: &str,
    sink: &StageSink,
) -> Result<(), String> {
    let mut a = base_args();
    a.extend(["-f", "mp4", "-i", "pipe:0", "-vn", "-filter_complex"].map(String::from));
    a.push(audio_filters_sel(group, &plan.audio));
    for j in 0..group.len() {
        a.extend(["-map".to_string(), format!("[a{j}]")]);
    }
    a.extend(audio_encoder_args_sel(inner, group));
    a.extend(["-movflags", "+faststart", "-f", "mp4", "-y"].map(String::from));
    let mut args = os(a);
    args.push(out.into());
    let only: Option<Vec<u32>> = audio_feed.then(|| {
        group
            .iter()
            .filter_map(|i| track_ids.get(*i).copied())
            .collect()
    });
    // the priming of the audio is part of the decoded samples the plan counts: no edit list may drop it
    let mut feeds = vec![Feed::Bytes(strip_edit_lists(init))];
    feeds.extend(
        all[plan.audio.first..=plan.audio.last]
            .iter()
            .map(|f| Feed::Fragment {
                path: f.path.clone(),
                retime: None,
                select: None,
                hash: Some(f.hash),
                only: only.clone(),
            }),
    );
    run_ffmpeg(inner, tag, &args, feeds, Duration::from_secs(300), sink)
}

/// Boundary processing: cut pieces re-encoded, whole fragments copied, audio cut once, then joined without re-encoding. The boundary re-encode and the audio
/// processes are independent of each other and run side by side.
#[allow(clippy::too_many_arguments)]
fn boundary(
    inner: &Inner,
    init: &[u8],
    video: &isobmff::TrackInit,
    tpf: u64,
    all: &[SegFile],
    plan: &Plan,
    part: &Path,
    inp: &ExactInput<'_>,
    stem: &str,
    temps: &mut TempFiles,
    processes: &mut u32,
    sink: &StageSink,
    mode: AudioMode,
) -> Result<(), String> {
    let tracks = inner.cfg.tracks.len();
    let id = inp.id.0;
    let cut_pieces: Vec<(usize, u32, u32)> = plan
        .pieces
        .iter()
        .filter_map(|(i, p)| match p {
            Piece::Cut { from, to } => Some((*i, *from, *to)),
            Piece::Copy => None,
        })
        .collect();
    // the audio plan: groups of tracks, one process per group
    let info = parse_init(init).map_err(|e| format!("init: {e}"))?;
    let track_ids: Vec<u32> = info.audio().iter().map(|t| t.id).collect();
    if tracks > 0 && track_ids.len() != tracks {
        return Err(format!("audio-track-count {} != {tracks}", track_ids.len()));
    }
    let per_track = matches!(mode, AudioMode::PerTrack | AudioMode::PerTrackAudioFeed);
    let audio_feed = matches!(
        mode,
        AudioMode::CombinedAudioFeed | AudioMode::PerTrackAudioFeed
    );
    let groups: Vec<Vec<usize>> = if tracks == 0 {
        Vec::new()
    } else if per_track {
        (0..tracks).map(|i| vec![i]).collect()
    } else {
        vec![(0..tracks).collect()]
    };
    let audio_paths: Vec<PathBuf> = (0..groups.len())
        .map(|g| inner.dir.join(format!(".export-{id}-{stem}.audio{g}.part")))
        .collect();
    temps.0.extend(audio_paths.iter().cloned());
    let boundary_path = inner.dir.join(format!(".export-{id}-{stem}.boundary.part"));
    if !cut_pieces.is_empty() {
        temps.0.push(boundary_path.clone());
        *processes += 1;
    }
    *processes += groups.len() as u32;

    // 1. the re-encoded boundary pieces (one process; absent when the window is fragment-aligned)
    let boundary_stage = || -> Result<Vec<Vec<u8>>, String> {
        if cut_pieces.is_empty() {
            return Ok(Vec::new());
        }
        let mut offset = 0u32;
        let mut sel = Vec::new();
        let mut keys = vec!["eq(n,0)".to_string()];
        let mut produced = 0u32;
        let mut feeds = vec![Feed::Bytes(init.to_vec())];
        for (k, (i, from, to)) in cut_pieces.iter().enumerate() {
            sel.push(format!("between(n,{},{})", offset + from, offset + to));
            if k > 0 {
                keys.push(format!("eq(n,{produced})"));
            }
            produced += to - from + 1;
            offset += all[*i].frames;
            feeds.push(Feed::Fragment {
                path: all[*i].path.clone(),
                retime: None,
                select: None,
                hash: Some(all[*i].hash),
                only: None,
            });
        }
        let mut a = base_args();
        a.extend(["-f", "mp4", "-i", "pipe:0", "-map", "0:v:0", "-an", "-vf"].map(String::from));
        a.push(format!(
            "select='{}',setpts=N/({}*TB),format=yuv420p",
            sel.join("+"),
            inner.cfg.fps
        ));
        a.extend(["-fps_mode", "passthrough"].map(String::from));
        a.extend(encoder_args(inner, &format!("expr:{}", keys.join("+"))));
        a.extend([
            "-video_track_timescale".to_string(),
            video.timescale.to_string(),
            "-movflags".to_string(),
            "frag_keyframe+empty_moov+default_base_moof".to_string(),
            "-f".to_string(),
            "mp4".to_string(),
            "-y".to_string(),
        ]);
        let mut args = os(a);
        args.push((&boundary_path).into());
        run_ffmpeg(
            inner,
            "export-boundary",
            &args,
            feeds,
            Duration::from_secs(120),
            sink,
        )?;
        let bytes = fs::read(&boundary_path).map_err(|e| format!("boundary-read: {e}"))?;
        let (binit, frags) =
            isobmff::split_fragments(&bytes).map_err(|e| format!("boundary-split: {e}"))?;
        if frags.len() != cut_pieces.len() {
            return Err(format!(
                "boundary-fragments {} != {}",
                frags.len(),
                cut_pieces.len()
            ));
        }
        // the re-encoded pictures must be decodable with the session's decoder configuration
        if isobmff::avcc(&binit) != isobmff::avcc(init) {
            return Err("boundary-parameters-differ".into());
        }
        let bi = parse_init(&binit).map_err(|e| format!("boundary-init: {e}"))?;
        if bi.video().map(|v| v.timescale) != Some(video.timescale) {
            return Err("boundary-time-scale-differs".into());
        }
        for (f, (_, from, to)) in frags.iter().zip(&cut_pieces) {
            let d = isobmff::fragment_detail(f).map_err(|e| format!("boundary-fragment: {e}"))?;
            let ok = d.len() == 1
                && d[0].samples.len() as u32 == to - from + 1
                && d[0].samples.iter().all(|s| u64::from(s.duration) == tpf)
                && d[0].samples[0].flags & 0x0001_0000 == 0;
            if !ok {
                return Err("boundary-fragment-shape".into());
            }
        }
        Ok(frags)
    };

    // 2. the audio, decoded from the fragments, cut to the exact samples and encoded once per track; side by side with the boundary
    let (cut_frags, audio_results) = std::thread::scope(|sc| {
        let handles: Vec<_> = groups
            .iter()
            .zip(&audio_paths)
            .enumerate()
            .map(|(g, (group, out))| {
                let (track_ids, sink) = (&track_ids, sink);
                let tag = if per_track {
                    format!("export-audio-{g}")
                } else {
                    "export-audio".to_string()
                };
                sc.spawn(move || {
                    audio_process(
                        inner, init, all, plan, group, track_ids, audio_feed, out, &tag, sink,
                    )
                })
            })
            .collect();
        let cut = boundary_stage();
        let audio: Vec<Result<(), String>> = handles
            .into_iter()
            .map(|h| h.join().unwrap_or(Err("audio-thread-panicked".into())))
            .collect();
        (cut, audio)
    });
    let cut_frags = cut_frags?;
    for r in audio_results {
        r?;
    }
    // 3. the video stream on the clip's own axis (the first picture at decode time 0), joined with the audio without re-encoding
    let mut stream = vec![Feed::Bytes(strip_edit_lists(init))];
    let mut cut_iter = cut_frags.into_iter();
    for (i, piece) in &plan.pieces {
        let f = &all[*i];
        match piece {
            Piece::Copy => stream.push(Feed::Fragment {
                path: f.path.clone(),
                retime: Some((video.id, (f.slot0 - plan.first_slot) * tpf)),
                select: Some(video.id),
                hash: Some(f.hash),
                only: None,
            }),
            Piece::Cut { from, .. } => {
                let mut b = cut_iter.next().ok_or("boundary-fragment-missing")?;
                let first = f.slot0 + u64::from(*from);
                isobmff::retime_fragment(&mut b, None, video.id, (first - plan.first_slot) * tpf)
                    .map_err(|e| format!("retime: {e}"))?;
                stream.push(Feed::Bytes(b));
            }
        }
    }
    let mut a = base_args();
    a.extend(["-f", "mp4", "-i", "pipe:0"].map(String::from));
    for p in &audio_paths {
        a.push("-i".into());
        a.push(p.to_string_lossy().to_string());
    }
    a.extend(["-map", "0:v:0"].map(String::from));
    if per_track {
        for i in 0..tracks {
            a.extend(["-map".to_string(), format!("{}:a:0", i + 1)]);
        }
    } else {
        for i in 0..tracks {
            a.extend(["-map".to_string(), format!("1:a:{i}")]);
        }
    }
    a.extend(["-c", "copy", "-movflags", "+faststart", "-f", "mp4", "-y"].map(String::from));
    let mut args = os(a);
    args.push(part.into());
    *processes += 1;
    run_ffmpeg(
        inner,
        "export-join",
        &args,
        stream,
        Duration::from_secs(300),
        sink,
    )
}

/// The init segment without its edit lists (`edts` boxes renamed to `free`, same size): the clip's video starts at decode time zero, not after the start
/// delay of the live encoder, and the file never depends on an edit list for the picture.
#[must_use]
pub(crate) fn strip_edit_lists(init: &[u8]) -> Vec<u8> {
    let mut out = init.to_vec();
    // walk moov -> trak -> edts without a parser dependency: boxes are (size, type) pairs
    fn walk(buf: &mut [u8], start: usize, end: usize, depth: u8) {
        let mut at = start;
        while at + 8 <= end {
            let size =
                u32::from_be_bytes([buf[at], buf[at + 1], buf[at + 2], buf[at + 3]]) as usize;
            if size < 8 || at + size > end {
                return;
            }
            let kind: [u8; 4] = [buf[at + 4], buf[at + 5], buf[at + 6], buf[at + 7]];
            match &kind {
                b"edts" => buf[at + 4..at + 8].copy_from_slice(b"free"),
                b"moov" | b"trak" if depth < 3 => walk(buf, at + 8, at + size, depth + 1),
                _ => {}
            }
            at += size;
        }
    }
    let end = out.len();
    walk(&mut out, 0, end, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((8 + body.len()) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn edit_lists_are_renamed_in_place_and_nothing_else_changes() {
        let elst = bx(b"elst", &[0u8; 16]);
        let edts = bx(b"edts", &elst);
        let tkhd = bx(b"tkhd", &[0u8; 8]);
        let trak = bx(b"trak", &[tkhd.clone(), edts].concat());
        let moov = bx(b"moov", &trak);
        let init = [bx(b"ftyp", b"isom0000"), moov].concat();
        let out = strip_edit_lists(&init);
        assert_eq!(out.len(), init.len());
        assert!(out.windows(4).any(|w| w == b"free"));
        assert!(!out.windows(4).any(|w| w == b"edts"));
        assert!(
            out.windows(4).any(|w| w == b"elst"),
            "the content is untouched"
        );
        let diff = out.iter().zip(&init).filter(|(a, b)| a != b).count();
        assert_eq!(diff, 4, "exactly the four bytes of the box name");
    }

    #[test]
    fn the_audio_filter_cuts_every_track_to_the_planned_samples() {
        let a = AudioPlan {
            first: 0,
            last: 1,
            trim_start: 1_234,
            trim_end: 98_765,
            true_start: 0,
            true_end: 0,
            preroll: true,
            tail_missing: 0,
        };
        let g = audio_filters(3, &a);
        assert_eq!(
            g.matches("atrim=start_sample=1234:end_sample=98765")
                .count(),
            3
        );
        assert!(g.contains("[0:a:2]") && g.contains("[a2]"));
    }
}
