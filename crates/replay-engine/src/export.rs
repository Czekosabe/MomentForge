//! Save Clip: the acceptance of a command (one point: `T` fixed on the session timeline), the bounded wait for the fragment that holds `T`, the assembly
//! of a clip from closed fragments, a verified publication, and the release of the protection (always, whatever happened).

use crate::session::{Engine, Inner, SegFile, apply_evictions, lock, log_call};
use crate::types::{Cause, EngineError, EngineState, ExportStrategy, SaveMarks, SaveReport};
use replay_buffer::{BufferError, SaveId, SaveOutcome, SessionId, Us};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The handle of an accepted save. Its fields never change after the acceptance.
#[derive(Debug, Clone)]
pub struct SaveHandle {
    pub id: SaveId,
    pub session: SessionId,
    /// The moment of acceptance on the session timeline (microseconds since the origin) and the requested length.
    pub t_us: Us,
    pub x_us: Us,
    slot: Arc<(Mutex<Option<SaveReport>>, Condvar)>,
}

impl SaveHandle {
    /// The finished report, or `None` while the export is still running.
    #[must_use]
    pub fn try_report(&self) -> Option<SaveReport> {
        lock(&self.slot.0).clone()
    }

    /// Waits for the report (bounded).
    #[must_use]
    pub fn wait(&self, timeout: Duration) -> Option<SaveReport> {
        let (m, cv) = &*self.slot;
        let mut g = lock(m);
        let until = Instant::now() + timeout;
        while g.is_none() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            g = cv
                .wait_timeout(g, left)
                .map(|(g, _)| g)
                .unwrap_or_else(|e| e.into_inner().0);
        }
        g.clone()
    }
}

struct ReleaseGuard<'a> {
    inner: &'a Inner,
    id: SaveId,
    /// The protection of the fragment before the range (the audio pre-roll), a second save of the buffer model; released with the first.
    shadow: Option<SaveId>,
    outcome: SaveOutcome,
    reserved: u64,
}

impl Drop for ReleaseGuard<'_> {
    fn drop(&mut self) {
        let mut g = lock(&self.inner.shared);
        g.export_bytes_in_progress = g.export_bytes_in_progress.saturating_sub(self.reserved);
        if let Ok(ev) = g.buffer.release_save(self.id, self.outcome) {
            apply_evictions(&mut g, ev);
        }
        if let Some(s) = self.shadow
            && let Ok(ev) = g.buffer.release_save(s, self.outcome)
        {
            apply_evictions(&mut g, ev);
        }
        drop(g);
        self.inner.active_exports.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Engine {
    /// Accepts a Save Clip command. `accepted_at` is the moment the command was accepted (the controller's `now`); `T` is its position on the session
    /// timeline and is never recomputed. The export runs on its own thread; this call only registers the request (protecting the range) and returns.
    pub fn request_save(
        &self,
        accepted_at: Instant,
        length: Duration,
        out_dir: &Path,
    ) -> Result<SaveHandle, EngineError> {
        let inner = &self.inner;
        let t_us = accepted_at
            .checked_duration_since(inner.origin)
            .ok_or(EngineError::Save("the command precedes the session".into()))?
            .as_micros() as Us;
        let x_us = length.as_micros() as Us;
        if x_us == 0 || x_us > inner.cfg.history.as_micros() as Us {
            return Err(EngineError::Save("InvalidLength".into()));
        }
        let (id, session, shadow) = {
            let mut g = lock(&inner.shared);
            if matches!(g.state, EngineState::Stopped | EngineState::Fault(_)) && g.segs.is_empty()
            {
                return Err(EngineError::NotRunning);
            }
            // the number of exports in flight is limited here, under the lock that also counts the new one (the model holds two saves per export: the
            // range and its audio pre-roll), so two commands at the same moment cannot both pass
            if inner.active_exports.load(Ordering::SeqCst) >= inner.cfg.max_saves as u64 {
                return Err(EngineError::Save("ResourceLimit(\"saves\")".into()));
            }
            let session = g.session;
            let id = g
                .buffer
                .request_save(t_us, x_us)
                .map_err(|e| EngineError::Save(format!("{e:?}")))?;
            // the fragment before the range is needed to rebuild the first audio packet exactly: it is protected now, under the same lock, before any rotation
            let mut shadow = None;
            if inner.strategy() != ExportStrategy::WholeFragments && t_us >= x_us {
                let frag = u64::from(inner.cfg.fragment_seconds) * 1_000_000;
                if let Ok(s) = g.buffer.request_save(t_us - x_us, frag) {
                    match g.buffer.resolve_save(s, true) {
                        Ok(_) => shadow = Some(s),
                        Err(_) => {
                            // nothing before the range: no pre-roll (the first packet of the decode is then the first packet that exists)
                            let _ = g.buffer.release_save(s, SaveOutcome::Cancelled);
                        }
                    }
                }
            }
            inner.active_exports.fetch_add(1, Ordering::SeqCst);
            (id, session, shadow)
        };
        // the range is pinned: how long the command took from its acceptance to the protection of its range
        let pinned_ms = accepted_at.elapsed().as_millis() as u64;
        // the audio mode is fixed at the acceptance (a test that switches modes between two commands must not race with the export threads)
        let mode = inner.audio_mode();
        let slot: Arc<(Mutex<Option<SaveReport>>, Condvar)> =
            Arc::new((Mutex::new(None), Condvar::new()));
        let handle = SaveHandle {
            id,
            session,
            t_us,
            x_us,
            slot: Arc::clone(&slot),
        };
        let inner2 = Arc::clone(inner);
        let out = out_dir.to_path_buf();
        let spawned = std::thread::Builder::new()
            .name("mf-replay-export".into())
            .spawn(move || {
                let report = run_export(
                    &inner2,
                    id,
                    session,
                    t_us,
                    x_us,
                    accepted_at,
                    &out,
                    shadow,
                    pinned_ms,
                    mode,
                );
                {
                    let mut g = lock(&inner2.shared);
                    if g.reports.len() >= 64 {
                        g.reports.remove(0);
                    }
                    g.reports.push(report.clone());
                }
                let (m, cv) = &*slot;
                *lock(m) = Some(report);
                cv.notify_all();
            });
        if spawned.is_err() {
            // the thread could not start: the protection must not stay behind
            let mut g = lock(&inner.shared);
            for s in std::iter::once(id).chain(shadow) {
                if let Ok(ev) = g.buffer.release_save(s, SaveOutcome::Failed) {
                    apply_evictions(&mut g, ev);
                }
            }
            drop(g);
            inner.active_exports.fetch_sub(1, Ordering::SeqCst);
            return Err(EngineError::Save("cannot start the export thread".into()));
        }
        Ok(handle)
    }
}

pub(crate) fn failed(
    id: SaveId,
    session: SessionId,
    t: Us,
    x: Us,
    accepted_at: Instant,
    why: impl Into<String>,
) -> SaveReport {
    SaveReport {
        id,
        session,
        t_us: t,
        x_us: x,
        clip_from_us: 0,
        clip_to_us: 0,
        fragments: 0,
        video_samples: 0,
        path: None,
        bytes: 0,
        complete: false,
        cause: Cause::ExportFailed,
        ready_ms: accepted_at.elapsed().as_millis() as u64,
        failure: Some(why.into()),
        strategy: ExportStrategy::WholeFragments,
        first_slot: None,
        last_slot: None,
        audio_true: None,
        audio_preroll: false,
        audio_tail_missing: 0,
        export_ms: 0,
        processes: 0,
        stages: Vec::new(),
        marks: SaveMarks::default(),
        audio_mode: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn run_export(
    inner: &Inner,
    id: SaveId,
    session: SessionId,
    t: Us,
    x: Us,
    accepted_at: Instant,
    out_dir: &Path,
    shadow: Option<SaveId>,
    pinned_ms: u64,
    mode: crate::types::AudioMode,
) -> SaveReport {
    let ms = |at: Instant| at.saturating_duration_since(accepted_at).as_millis() as u64;
    let mut marks = SaveMarks {
        pinned_ms: Some(pinned_ms),
        started_ms: Some(ms(Instant::now())),
        ..SaveMarks::default()
    };
    let mut guard = ReleaseGuard {
        inner,
        id,
        shadow,
        outcome: SaveOutcome::Failed,
        reserved: 0,
    };
    // 1. the bounded wait for the data up to T (never blocks the capture or the UI: this is its own thread)
    let deadline = accepted_at + inner.cfg.tail_wait;
    let ticket = loop {
        if inner.cancel_exports.load(Ordering::SeqCst) {
            guard.outcome = SaveOutcome::Cancelled;
            return failed(id, session, t, x, accepted_at, "cancelled-by-stop");
        }
        let force = {
            let g = lock(&inner.shared);
            Instant::now() >= deadline
                || inner.stopping.load(Ordering::SeqCst)
                || matches!(g.state, EngineState::Fault(_) | EngineState::SourceLost(_))
        };
        let r = lock(&inner.shared).buffer.resolve_save(id, force);
        match r {
            Ok(t) if t.ready() => break t,
            // the bound is real: a range that is still not readable when the wait is over is a failure, never an endless wait
            Ok(_) if force => return failed(id, session, t, x, accepted_at, "tail-not-ready"),
            Ok(_) | Err(BufferError::NotYet) => std::thread::sleep(Duration::from_millis(30)),
            // nothing of the range is left in the history: the buffer was too short, the export did not fail
            Err(BufferError::NothingToSave) => {
                let mut rep = failed(id, session, t, x, accepted_at, "history-gone");
                rep.cause = Cause::HistoryShort;
                return rep;
            }
            Err(e) => return failed(id, session, t, x, accepted_at, format!("{e:?}")),
        }
    };
    marks.tail_ready_ms = Some(ms(Instant::now()));
    // the controlled delay of the test hook (the range is already pinned)
    let delay =
        Instant::now() + Duration::from_millis(inner.export_delay_ms.load(Ordering::SeqCst));
    while Instant::now() < delay && !inner.cancel_exports.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(20));
    }
    if ticket.actual.1 <= ticket.actual.0 {
        // nothing of the range is left in the history (it rotated out before the command was handled): the buffer was too short, the export did not fail
        let mut rep = failed(id, session, t, x, accepted_at, "history-gone");
        rep.cause = Cause::HistoryShort;
        return rep;
    }
    if inner.strategy() != ExportStrategy::WholeFragments {
        let inp = crate::exact::ExactInput {
            inner,
            id,
            session,
            t,
            x,
            accepted_at,
            out_dir,
            lo: ticket.actual.0,
            hi: ticket.actual.1,
            ticket_complete: ticket.complete,
            head_shortfall: ticket.head_shortfall,
            tail_shortfall: ticket.tail_shortfall,
            marks: marks.clone(),
            mode,
        };
        let rep = crate::exact::export_exact(&inp, inner.strategy());
        if rep.failure.is_none() {
            guard.outcome = SaveOutcome::Completed;
        }
        return rep;
    }
    // 2. the fragments: whole fragments inside [T - X, T) (the diagnostic strategy of Task 049)
    let (init_bytes, frags): (Vec<u8>, Vec<SegFile>) = {
        let g = lock(&inner.shared);
        let Some((init, _)) = g.init.clone() else {
            return failed(id, session, t, x, accepted_at, "init-missing");
        };
        let mut v: Vec<SegFile> = ticket
            .slices
            .iter()
            .filter_map(|s| g.segs.get(&s.no.0).cloned())
            .filter(|s| s.start_us >= ticket.requested.0 && s.end_us <= ticket.requested.1)
            .collect();
        v.sort_by_key(|s| s.start_us);
        (init, v)
    };
    if frags.is_empty() {
        return failed(id, session, t, x, accepted_at, "no-whole-fragment-in-range");
    }
    // 3. the disk quota of exports (the output is about the size of the fragments)
    let need: u64 = frags.iter().map(|f| f.bytes).sum::<u64>() + 8 * 1024 * 1024;
    {
        let mut g = lock(&inner.shared);
        if g.export_bytes_in_progress + need > inner.cfg.export_budget_bytes {
            return failed(id, session, t, x, accepted_at, "export-quota");
        }
        g.export_bytes_in_progress += need;
        guard.reserved = need;
    }
    // 4. every fragment must still be exactly what the watcher verified
    for f in &frags {
        match fs::metadata(&f.path) {
            Ok(m) if m.len() == f.bytes => {}
            _ => {
                return failed(
                    id,
                    session,
                    t,
                    x,
                    accepted_at,
                    "fragment-changed-or-missing",
                );
            }
        }
    }
    let stem = unique_stem(out_dir);
    let part = out_dir.join(format!(".{stem}.mf-tmp-{}.part", id.0));
    let video_samples: u64 = {
        let g = lock(&inner.shared);
        let vid = g.init.as_ref().and_then(|(_, i)| i.video().map(|v| v.id));
        frags
            .iter()
            .filter_map(|f| vid.and_then(|v| f.info.track(v)))
            .map(|t| u64::from(t.samples))
            .sum()
    };
    if let Err(e) = remux(inner, &init_bytes, &frags, &part) {
        let _ = fs::remove_file(&part);
        return failed(id, session, t, x, accepted_at, e);
    }
    if let Err(e) = verify(inner, &part, video_samples, None) {
        let _ = fs::remove_file(&part);
        return failed(id, session, t, x, accepted_at, e);
    }
    // 5. the publication: a unique name, never an overwrite
    let (path, bytes) = match publish(&part, out_dir, &stem) {
        Ok(p) => p,
        Err(e) => {
            let _ = fs::remove_file(&part);
            return failed(id, session, t, x, accepted_at, e);
        }
    };
    guard.outcome = SaveOutcome::Completed;
    let from = frags.first().map_or(0, |f| f.start_us);
    let to = frags.last().map_or(0, |f| f.end_us);
    let tail = t.saturating_sub(ticket.actual.1);
    let cause = if tail > 0 {
        Cause::TailNotArrived
    } else if ticket.head_shortfall > 0 {
        Cause::HistoryShort
    } else {
        Cause::FragmentRounding
    };
    let complete = from == ticket.requested.0 && to == ticket.requested.1;
    SaveReport {
        id,
        session,
        t_us: t,
        x_us: x,
        clip_from_us: from,
        clip_to_us: to,
        fragments: frags.len(),
        video_samples,
        path: Some(path),
        bytes,
        complete,
        cause: if complete { Cause::None } else { cause },
        ready_ms: accepted_at.elapsed().as_millis() as u64,
        failure: None,
        strategy: ExportStrategy::WholeFragments,
        first_slot: None,
        last_slot: None,
        audio_true: None,
        audio_preroll: false,
        audio_tail_missing: 0,
        export_ms: 0,
        processes: 2,
        stages: Vec::new(),
        marks: SaveMarks::default(),
        audio_mode: None,
    }
}

pub(crate) fn unique_stem(out_dir: &Path) -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let _ = out_dir;
    format!("Instant Replay {secs}-{nanos:09}")
}

/// Streams `init.mp4` and the fragments into one FFmpeg process that copies them into a finished MP4 on the zero axis (no re-encoding).
fn remux(inner: &Inner, init: &[u8], frags: &[SegFile], part: &Path) -> Result<(), String> {
    if let Some(parent) = part.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("output-folder: {e}"))?;
    }
    log_call(&inner.cfg, &inner.calls, "export-remux");
    let job = proc_job::Job::new_kill_on_close().map_err(|e| format!("job-object-{e}"))?;
    let mut cmd = Command::new(&inner.cfg.ffmpeg);
    cmd.args([
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-f",
        "mp4",
        "-i",
        "pipe:0",
    ])
    .args([
        "-map",
        "0",
        "-c",
        "copy",
        "-movflags",
        "+faststart",
        "-avoid_negative_ts",
        "make_zero",
    ])
    .args(["-f", "mp4", "-y"])
    .arg(part)
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    let mut child = proc_job::spawn_in_job(&job, &mut cmd)?;
    let mut stdin = child.stdin.take().ok_or("no-remux-input")?;
    let mut stderr = child.stderr.take();
    let err_reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut s = String::new();
        if let Some(e) = stderr.as_mut() {
            let mut buf = Vec::new();
            let _ = e.take(4096).read_to_end(&mut buf);
            s = String::from_utf8_lossy(&buf).to_string();
        }
        s
    });
    let paths: Vec<(PathBuf, u64)> = frags.iter().map(|f| (f.path.clone(), f.hash)).collect();
    let init = init.to_vec();
    let cancel = &inner.cancel_exports;
    let feed = std::thread::scope(|sc| {
        let h = sc.spawn(|| -> Result<(), String> {
            stdin
                .write_all(&init)
                .map_err(|e| format!("remux-pipe: {e}"))?;
            for (p, hash) in &paths {
                if cancel.load(Ordering::SeqCst) {
                    return Err("cancelled-by-stop".into());
                }
                let b = fs::read(p).map_err(|e| format!("fragment-read: {e}"))?;
                if crate::isobmff::fnv1a(&b) != *hash {
                    return Err("fragment-changed: the bytes differ from what was verified".into());
                }
                stdin
                    .write_all(&b)
                    .map_err(|e| format!("remux-pipe: {e}"))?;
            }
            Ok(())
        });
        h.join().unwrap_or(Err("feeder-panicked".into()))
    });
    drop(stdin);
    let limit = Instant::now() + Duration::from_secs(120);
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
    let err = err_reader.join().unwrap_or_default();
    feed?;
    match status {
        Some(s) if s.success() => Ok(()),
        Some(s) => Err(format!(
            "remux-exit-{}: {}",
            s.code().unwrap_or(-1),
            err.trim()
        )),
        None => Err("remux-timeout-or-cancelled".into()),
    }
}

/// An independent look at the finished file: the streams exist and the video packet count is what the fragments announced.
pub(crate) fn verify(
    inner: &Inner,
    path: &Path,
    expected_video: u64,
    sink: Option<&crate::exact::StageSink>,
) -> Result<(), String> {
    log_call(&inner.cfg, &inner.calls, "export-verify");
    let started = Instant::now();
    let started_ms = sink.map_or(0, |s| s.accepted_at.elapsed().as_millis() as u64);
    // the probe is supervised like every other process: in a job (the tree dies with it), bounded in time, its cost accounted
    let job = proc_job::Job::new_kill_on_close().map_err(|e| format!("job-object-{e}"))?;
    let mut cmd = Command::new(&inner.cfg.ffprobe);
    cmd.args([
        "-v",
        "error",
        "-count_packets",
        "-show_entries",
        "stream=codec_type,nb_read_packets",
        "-of",
        "csv=p=0",
    ])
    .arg(path)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    let mut child =
        proc_job::spawn_in_job(&job, &mut cmd).map_err(|e| format!("verify-start: {e}"))?;
    let pid = child.id();
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(o) = stdout.as_mut() {
            let _ = o.take(64 * 1024).read_to_end(&mut buf);
        }
        buf
    });
    let limit = Instant::now() + Duration::from_secs(120);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() < limit && !inner.cancel_exports.load(Ordering::SeqCst) => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => {
                job.terminate(1);
                let _ = child.wait();
                break None;
            }
        }
    };
    let stdout_bytes = reader.join().unwrap_or_default();
    if let Some(s) = sink {
        let acct = job.accounting().unwrap_or_default();
        s.push(crate::types::StageRecord {
            save: s.save,
            session: s.session,
            tag: "export-verify".into(),
            pid,
            started_ms,
            wall_ms: started.elapsed().as_millis() as u64,
            cpu_user_ms: acct.user_ms,
            cpu_kernel_ms: acct.kernel_ms,
            read_bytes: acct.read_bytes,
            write_bytes: acct.write_bytes,
            ok: status.is_some_and(|x| x.success()),
            ..crate::types::StageRecord::default()
        });
    }
    if !status.is_some_and(|x| x.success()) {
        return Err("verify-ffprobe-failed".into());
    }
    let text = String::from_utf8_lossy(&stdout_bytes).to_string();
    let (mut video, mut audio) = (None, 0usize);
    for l in text.lines() {
        let mut it = l.trim().split(',');
        match (it.next(), it.next().and_then(|n| n.parse::<u64>().ok())) {
            (Some("video"), Some(n)) => video = Some(n),
            (Some("audio"), Some(n)) if n > 0 => audio += 1,
            _ => {}
        }
    }
    if video != Some(expected_video) {
        return Err(format!(
            "verify-video-packets {video:?} != {expected_video}"
        ));
    }
    if audio != inner.cfg.tracks.len() {
        return Err(format!(
            "verify-audio-streams {audio} != {}",
            inner.cfg.tracks.len()
        ));
    }
    Ok(())
}

/// Moves the finished temporary file to a name that did not exist (never overwrites).
pub(crate) fn publish(part: &Path, out_dir: &Path, stem: &str) -> Result<(PathBuf, u64), String> {
    let bytes = fs::metadata(part).map_err(|e| format!("part: {e}"))?.len();
    for n in 0..1000u32 {
        let name = if n == 0 {
            format!("{stem}.mp4")
        } else {
            format!("{stem} ({n}).mp4")
        };
        let target = out_dir.join(name);
        // a hard link appears complete in one step and never replaces an existing name (no empty placeholder is ever visible to the library)
        match fs::hard_link(part, &target) {
            Ok(()) => {
                let _ = fs::remove_file(part);
                return Ok((target, bytes));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {} // a file system without hard links: reserve the name, then rename
        }
        // create_new reserves the name atomically; the rename then replaces only our own empty reservation
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(_) => {
                return match fs::rename(part, &target) {
                    Ok(()) => Ok((target, bytes)),
                    Err(e) => {
                        let _ = fs::remove_file(&target);
                        Err(format!("publish: {e}"))
                    }
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("publish-name: {e}")),
        }
    }
    Err("publish-no-free-name".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishing_never_overwrites_and_picks_the_next_free_name() {
        let d = std::env::temp_dir().join(format!("mf-publish-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("dir");
        fs::write(d.join("Clip.mp4"), b"the user's own file").expect("existing");
        let part = d.join(".Clip.mf-tmp-1.part");
        fs::write(&part, b"new clip").expect("part");
        let (p, n) = publish(&part, &d, "Clip").expect("published");
        assert_eq!(p, d.join("Clip (1).mp4"));
        assert_eq!(n, 8);
        assert_eq!(
            fs::read(d.join("Clip.mp4")).expect("old"),
            b"the user's own file",
            "an existing file is untouched"
        );
        assert!(!part.exists(), "the temporary file is gone");
        let _ = fs::remove_dir_all(&d);
    }
}
