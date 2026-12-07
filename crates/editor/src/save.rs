//! The whole "cut and save" flow: open → plan → (the caller shows the plan and gets the user's acceptance) → write to temporary files → verify →
//! publish, on top of `edit_core::savesafe`. The source is only ever read.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use edit_core::plan::FastSavePlan;
use edit_core::recovery::{Owner, Registry};
use edit_core::savesafe::{CancelToken, Progress, SaveJob, SaveOutcome, SourceGuard, run_save};
use player_ffmpeg::Ffmpeg;
use player_ffmpeg::mux::{CANCELLED, MetaReport, RECOMPUTED, RemuxJob, RemuxReport};

use crate::disk;
use crate::facts::{self, MAX_SCAN_PACKETS, Prepared};
use crate::job::{estimate_bytes, remux_job};
use crate::verify::{VerifyReport, verify_output};

/// A recording opened for editing.
#[derive(Debug, Clone)]
pub struct Opened {
    /// Scan and planning facts.
    pub prepared: Prepared,
    /// Guard that detects a change of the file after this point.
    pub guard: SourceGuard,
}

/// Scans `input` and prepares it for planning. The guard is captured BEFORE the scan and checked after it, so a file that changes while being
/// scanned is refused.
pub fn open_for_edit(
    ff: &Ffmpeg,
    input: &Path,
    cancel: &dyn Fn() -> bool,
) -> Result<Opened, String> {
    open_with(input, &|s| ff.scan(s, cancel, MAX_SCAN_PACKETS))
}

/// The same as [`open_for_edit`], but the file is read by the media helper process (FFI-ISO-01): a demuxer crash or hang cannot take the editor down.
pub fn open_for_edit_isolated(
    iso: &crate::isolated::Isolation,
    input: &Path,
    cancel: &dyn Fn() -> bool,
) -> Result<Opened, String> {
    open_with(input, &|s| iso.scan(Path::new(s), cancel, MAX_SCAN_PACKETS))
}

fn open_with(
    input: &Path,
    scan: &dyn Fn(&str) -> Result<player_ffmpeg::mux::Scan, String>,
) -> Result<Opened, String> {
    let guard = SourceGuard::capture(input).map_err(|e| format!("cannot read the file: {e}"))?;
    let s = input.to_str().ok_or("the path is not valid Unicode")?;
    let scan = scan(s)?;
    guard.verify().map_err(|e| e.to_string())?;
    let ext = input
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut prepared = facts::prepare(scan, &ext).map_err(|e| e.to_string())?;
    // Task 021 (L-146): a key-frame flag and clean timestamps do not make a copy start safe; the sample tables of an MP4 do. Only POSITIVE evidence
    // restricts (a non-IDR or leading-picture sync sample is never a copy start); files the proof cannot read (Matroska, fragmented, other codecs) keep
    // the packet-index rules unchanged. A sample count that disagrees with the scan means the two views are not the same stream: no restriction is made.
    if let Ok(map) =
        edit_core::gop::scan_access_points(input, &std::sync::atomic::AtomicBool::new(false))
        && map.samples as usize == prepared.facts.video.len()
        && !map.is_closed()
    {
        prepared
            .facts
            .video
            .retain_clean_starts(|i| !map.is_unsafe(i));
    }
    Ok(Opened { prepared, guard })
}

/// One published file.
#[derive(Debug, Clone)]
pub struct FileReport {
    /// Final path.
    pub path: PathBuf,
    /// What the writer did.
    pub remux: RemuxReport,
    /// What the read-back check saw.
    pub verify: VerifyReport,
}

/// What happened to the metadata, for the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataSummary {
    /// Keys copied (per stream / container).
    pub transferred: Vec<MetaReport>,
    /// Things the muxer writes itself (a fixed statement, see `player_ffmpeg::mux::RECOMPUTED`).
    pub recomputed: Vec<&'static str>,
}

/// Result of a save.
#[derive(Debug)]
pub struct SaveReport {
    /// Published files and the error (if any) that stopped the job.
    pub outcome: SaveOutcome,
    /// Reports of the published files.
    pub files: Vec<FileReport>,
    /// Metadata account (from the first file; the same rules apply to all).
    pub metadata: Option<MetadataSummary>,
}

/// Writes `plan` as stream-copy files named `names` into `out_dir` (never overwriting, temp file → verify → publish). `plan` must have been made
/// from `opened.prepared.facts`.
#[allow(clippy::too_many_arguments)] // one flat call per save; a parameter struct would only rename the same inputs
pub fn fast_save(
    ff: &Ffmpeg,
    opened: &Opened,
    plan: &FastSavePlan,
    out_dir: &Path,
    names: &[String],
    cancel: &CancelToken,
    registry: Option<(&Registry, Owner)>,
    progress: &mut dyn FnMut(Progress),
) -> SaveReport {
    fast_save_with(
        ff,
        &|job, c, p| ff.remux(job, c, p),
        None,
        opened,
        plan,
        out_dir,
        names,
        cancel,
        registry,
        progress,
    )
}

/// The writer of one stream-copy file: runs the job, polling the cancel function and reporting the fraction written.
pub type RemuxFn<'a> =
    dyn Fn(&RemuxJob, &dyn Fn() -> bool, &mut dyn FnMut(f32)) -> Result<RemuxReport, String> + 'a;

/// [`fast_save`] with the packet writer in the media helper process (FFI-ISO-01). The read-back verification still reads the written file in this
/// process; the SOURCE file (the untrusted one) is only ever opened by the helper.
#[allow(clippy::too_many_arguments)] // one flat call per save; a parameter struct would only rename the same inputs
pub fn fast_save_isolated(
    ff: &Ffmpeg,
    iso: &crate::isolated::Isolation,
    opened: &Opened,
    plan: &FastSavePlan,
    out_dir: &Path,
    names: &[String],
    cancel: &CancelToken,
    registry: Option<(&Registry, Owner)>,
    progress: &mut dyn FnMut(Progress),
) -> SaveReport {
    // Task 017-S (L-108 class): the file is decoded to the end after the copy and the pictures a decoder produces must equal the video packets; a cut that
    // leaves pictures which cannot be decoded (for example the leading pictures after an open-GOP key frame) is refused instead of published
    let tools = crate::exact::HelperTools::verify(&iso.ffmpeg_dir);
    let decode = |p: &Path, c: &dyn Fn() -> bool| match &tools {
        Ok(t) => crate::exact::decode_count(t, p, 0.0, None, c, &mut |_| {}),
        Err(e) => Err(format!(
            "the decode check of the written file cannot run: {e}"
        )),
    };
    fast_save_with(
        ff,
        &|job, c, p| iso.remux(job, c, p),
        Some(&decode),
        opened,
        plan,
        out_dir,
        names,
        cancel,
        registry,
        progress,
    )
}

/// Decodes a finished file to the end and returns the number of video pictures the decoder produced (an error for any decoder message).
pub type DecodeFn<'a> = dyn Fn(&Path, &dyn Fn() -> bool) -> Result<u64, String> + 'a;

#[allow(clippy::too_many_arguments)] // one flat call per save; a parameter struct would only rename the same inputs
fn fast_save_with(
    ff: &Ffmpeg,
    remux: &RemuxFn<'_>,
    decode: Option<&DecodeFn<'_>>,
    opened: &Opened,
    plan: &FastSavePlan,
    out_dir: &Path,
    names: &[String],
    cancel: &CancelToken,
    registry: Option<(&Registry, Owner)>,
    progress: &mut dyn FnMut(Progress),
) -> SaveReport {
    let input = opened.guard.path().to_string_lossy().into_owned();
    let jobs: Result<Vec<RemuxJob>, String> = plan
        .files
        .iter()
        .map(|f| remux_job(plan, f, &opened.prepared, &input, ""))
        .collect();
    let jobs = match jobs {
        Ok(j) => j,
        Err(e) => {
            return SaveReport {
                outcome: SaveOutcome {
                    published: vec![],
                    error: Some(edit_core::savesafe::SaveError::Io(e)),
                },
                files: vec![],
                metadata: None,
            };
        }
    };
    let estimates: Vec<u64> = jobs
        .iter()
        .map(|j| estimate_bytes(j, &opened.prepared))
        .collect();
    let remux_reports: RefCell<Vec<Option<RemuxReport>>> = RefCell::new(vec![None; jobs.len()]);
    let verify_reports: RefCell<Vec<Option<VerifyReport>>> = RefCell::new(vec![None; jobs.len()]);
    let sj = SaveJob {
        guard: &opened.guard,
        dir: out_dir,
        names,
        estimated_bytes: &estimates,
        cancel,
        registry,
    };
    let outcome = run_save(
        &sj,
        &|d| disk::free_bytes(d),
        &mut |i, tmp, c, prog| {
            let mut job = jobs[i].clone();
            job.output = tmp.to_string_lossy().into_owned();
            match remux(&job, &|| c.is_cancelled(), prog) {
                Ok(r) => {
                    remux_reports.borrow_mut()[i] = Some(r);
                    Ok(())
                }
                Err(e) if e == CANCELLED => Err("cancelled".into()),
                Err(e) => Err(e),
            }
        },
        &mut |i, tmp| {
            let rr = remux_reports.borrow()[i]
                .clone()
                .ok_or("internal: no writer report")?;
            let v = verify_output(
                ff,
                &tmp.to_string_lossy(),
                &jobs[i],
                &opened.prepared,
                &rr,
                &|| cancel.is_cancelled(),
            )?;
            if let Some(dc) = decode {
                let got = dc(Path::new(&*tmp.to_string_lossy()), &|| cancel.is_cancelled())
                    .map_err(|e| {
                        if e == "cancelled" {
                            e
                        } else {
                            format!("{e} (a cut can leave pictures that cannot be decoded, for example after an open-GOP key frame; use the exact save)")
                        }
                    })?;
                let want = v.packets.first().copied().unwrap_or(0) as u64;
                if got != want {
                    return Err(format!(
                        "a decoder produces {got} pictures from the {want} video packets of the written file (the cut leaves pictures that cannot be decoded, for example after an open-GOP key frame); use the exact save"
                    ));
                }
            }
            verify_reports.borrow_mut()[i] = Some(v);
            Ok(())
        },
        progress,
    );
    let rr = remux_reports.into_inner();
    let vr = verify_reports.into_inner();
    let mut files = Vec::new();
    for (i, p) in outcome.published.iter().enumerate() {
        if let (Some(Some(r)), Some(Some(v))) = (rr.get(i), vr.get(i)) {
            files.push(FileReport {
                path: p.clone(),
                remux: r.clone(),
                verify: v.clone(),
            });
        }
    }
    let metadata = files.first().map(|f| MetadataSummary {
        transferred: f.remux.metadata.clone(),
        recomputed: RECOMPUTED.to_vec(),
    });
    SaveReport {
        outcome,
        files,
        metadata,
    }
}
