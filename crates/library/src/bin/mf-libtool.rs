//! `mf-libtool` — headless benchmark and maintenance tool of the library crate (Phase 02-A). A measurement vehicle: it runs the library code
//! (database, scanner, queries, services) on real files or on deterministic records really written to SQLite, and prints JSON.
//!
//! ```text
//! mf-libtool bench-core  --corpus DIR --work DIR [--out FILE] [--bulk N]     LIB-01 … LIB-07, LIB-15 (real files)
//! mf-libtool bench-scale --work DIR [--sizes 1000,50000] [--seed N] [--out FILE]   LIB-08 … LIB-10 (synthetic records in SQLite)
//! mf-libtool gen-db      --db FILE --n N [--seed N] [--org]                  writes a synthetic library (--org: also tags, collections, notes, Task 023)
//! mf-libtool seed-smart  --db FILE --name NAME --rule TEXT                   stores a smart collection from the compact rule text (Task 023; isolated databases only)
//! mf-libtool make-real-library --corpus DIR --links DIR --library-dir DIR --n N [--out FILE]   N hard links to real corpus files in 6 game folders, indexed by the real scanner
//! mf-libtool hold        --db FILE --secs S                                  opens the library, runs one query, idles (memory sampling by a caller)
//! mf-libtool probe-files --list FILE [--out FILE]                            read-only metadata of the listed files (one path per line); output labelled clip-N, no paths
//! ```
//!
//! The work directory is created and emptied below the given path only if it carries the marker file written by this tool.

#![forbid(unsafe_code)]

use library::query::{ClipQuery, GameFilter, Reader, SortKey};
use library::scanner::{ScanOptions, ScanOutcome};
use library::service::{QueryRequest, QueryService};
use library::synth::{SynthSpec, fill_synthetic};
use library::{ClipState, Library};
use media_core::budget::CancelToken;
use media_core::model::MetaState;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

// ---- minimal JSON ----------------------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum J {
    Null,
    B(bool),
    I(i64),
    N(f64),
    S(String),
    A(Vec<J>),
    O(Vec<(String, J)>),
}

fn o(items: Vec<(&str, J)>) -> J {
    J::O(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}
fn s(v: impl Into<String>) -> J {
    J::S(v.into())
}
fn n(v: f64) -> J {
    J::N((v * 1000.0).round() / 1000.0)
}
fn i(v: impl TryInto<i64>) -> J {
    J::I(v.try_into().unwrap_or(i64::MAX))
}

impl J {
    fn render(&self, out: &mut String, depth: usize) {
        let pad = |out: &mut String, d: usize| {
            out.push('\n');
            for _ in 0..d {
                out.push_str("  ");
            }
        };
        match self {
            Self::Null => out.push_str("null"),
            Self::B(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::I(v) => {
                let _ = write!(out, "{v}");
            }
            Self::N(v) if v.is_finite() => {
                let _ = write!(out, "{v}");
            }
            Self::N(_) => out.push_str("null"),
            Self::S(t) => {
                out.push('"');
                for c in t.chars() {
                    match c {
                        '"' => out.push_str("\\\""),
                        '\\' => out.push_str("\\\\"),
                        '\n' => out.push_str("\\n"),
                        c if (c as u32) < 0x20 => {
                            let _ = write!(out, "\\u{:04x}", c as u32);
                        }
                        c => out.push(c),
                    }
                }
                out.push('"');
            }
            Self::A(v) if v.is_empty() => out.push_str("[]"),
            Self::A(v) => {
                out.push('[');
                for (k, x) in v.iter().enumerate() {
                    if k > 0 {
                        out.push(',');
                    }
                    pad(out, depth + 1);
                    x.render(out, depth + 1);
                }
                pad(out, depth);
                out.push(']');
            }
            Self::O(v) => {
                out.push('{');
                for (k, (key, x)) in v.iter().enumerate() {
                    if k > 0 {
                        out.push(',');
                    }
                    pad(out, depth + 1);
                    J::S(key.clone()).render(out, depth + 1);
                    out.push_str(": ");
                    x.render(out, depth + 1);
                }
                pad(out, depth);
                out.push('}');
            }
        }
    }
}

// ---- helpers ---------------------------------------------------------------------------------------------------------------------------------

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn pct(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn stats(v: &[f64]) -> J {
    let mut x = v.to_vec();
    x.sort_by(|a, b| a.total_cmp(b));
    o(vec![
        ("n", i(x.len())),
        ("min_ms", n(pct(&x, 0.0))),
        ("p50_ms", n(pct(&x, 0.5))),
        ("p95_ms", n(pct(&x, 0.95))),
        ("max_ms", n(pct(&x, 1.0))),
    ])
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|k| args.get(k + 1))
        .cloned()
}

const MARKER: &str = ".mf-libtool-work";

/// Creates an empty work directory. An existing directory is emptied only when it carries this tool's marker.
fn fresh_dir(dir: &Path) -> Res<()> {
    if dir.exists() {
        if !dir.join(MARKER).exists() {
            return Err(format!(
                "{} exists and is not a work directory of this tool; refusing to touch it",
                dir.display()
            )
            .into());
        }
        std::fs::remove_dir_all(dir)?;
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(
        dir.join(MARKER),
        b"work directory of mf-libtool; may be deleted by the tool",
    )?;
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Res<u64> {
    std::fs::create_dir_all(to)?;
    let mut bytes = 0;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let t = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            bytes += copy_tree(&e.path(), &t)?;
        } else {
            bytes += std::fs::copy(e.path(), &t)?;
            // keep the modification time of the source: copies of old files must not look like files being written
            let src_t = std::fs::metadata(e.path())?.modified()?;
            std::fs::OpenOptions::new()
                .write(true)
                .open(&t)?
                .set_modified(src_t)?;
        }
    }
    Ok(bytes)
}

/// FNV-1a over names, sizes and contents of all files below `root` (sorted).
fn fingerprint(root: &Path) -> Res<(u64, u64, u64)> {
    fn walk(d: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for e in std::fs::read_dir(d)? {
            let e = e?;
            if e.file_type()?.is_dir() {
                walk(&e.path(), out)?;
            } else {
                out.push(e.path());
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(root, &mut files)?;
    files.sort();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut total = 0u64;
    for f in &files {
        for b in f.strip_prefix(root)?.to_string_lossy().as_bytes() {
            h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
        let data = std::fs::read(f)?;
        total += data.len() as u64;
        for b in &data {
            h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    Ok((h, files.len() as u64, total))
}

fn file_len(p: &Path) -> u64 {
    std::fs::metadata(p).map_or(0, |m| m.len())
}

fn db_files_bytes(db: &Path) -> u64 {
    let mut t = file_len(db);
    for suffix in ["-wal", "-shm"] {
        let mut p = db.as_os_str().to_owned();
        p.push(suffix);
        t += file_len(Path::new(&p));
    }
    t
}

fn scan(lib: &mut Library, id: i64, opts: &ScanOptions) -> Res<library::ScanReport> {
    Ok(lib.scan_folder(id, opts, &CancelToken::new(), &mut |_| {})?)
}

fn progress_json(p: &library::ScanProgress) -> J {
    o(vec![
        ("dirs", i(p.dirs)),
        ("files_seen", i(p.files_seen)),
        ("new", i(p.new)),
        ("changed", i(p.changed)),
        ("unchanged", i(p.unchanged)),
        ("damaged", i(p.damaged)),
        ("unsupported", i(p.unsupported)),
        ("probe_errors", i(p.probe_errors)),
        ("unsettled", i(p.unsettled)),
        ("skipped_reparse", i(p.skipped_reparse)),
        ("skipped_other_ext", i(p.skipped_other_ext)),
        ("dir_errors", i(p.dir_errors)),
        ("marked_missing", i(p.marked_missing)),
        ("marked_unavailable", i(p.marked_unavailable)),
        ("detached", i(p.detached)),
    ])
}

fn report_json(r: &library::ScanReport) -> J {
    o(vec![
        ("outcome", s(format!("{:?}", r.outcome))),
        ("wall_ms", n(r.elapsed_ms as f64)),
        ("counters", progress_json(&r.progress)),
    ])
}

fn all_rows(db: &Path) -> Res<Vec<library::ClipRow>> {
    Ok(Reader::open(db)?.page(&ClipQuery::default(), 0, 100_000)?)
}

// ---- corpus expectations (from scripts/make-library-corpus.ps1) -------------------------------------------------------------------------

struct Expect {
    name: &'static str,
    /// (width, height, fps, seconds, audio tracks, video codec, container); `None` = no metadata expected.
    meta: Option<(i64, i64, i64, f64, i64, &'static str, &'static str)>,
    allowed: &'static [MetaState],
    note: &'static str,
}

const COMPLETE: &[MetaState] = &[MetaState::Complete];
const PARTIAL_OK: &[MetaState] = &[MetaState::Complete, MetaState::Partial];
const BAD: &[MetaState] = &[MetaState::Damaged, MetaState::Unsupported];

fn expectations() -> Vec<Expect> {
    vec![
        Expect {
            name: "Brickfall 2026-11-20 18-30-00.mp4",
            meta: Some((1920, 1080, 60, 6.0, 2, "h264", "mp4")),
            allowed: COMPLETE,
            note: "",
        },
        Expect {
            name: "Brickfall 2026-11-21 20-05-12.mp4",
            meta: Some((1280, 720, 30, 10.0, 1, "h264", "mp4")),
            allowed: COMPLETE,
            note: "",
        },
        Expect {
            name: "Brickfall 1440p.mp4",
            meta: Some((2560, 1440, 60, 4.0, 2, "h264", "mp4")),
            allowed: COMPLETE,
            note: "",
        },
        Expect {
            name: "Skyforge ace.mkv",
            meta: Some((1920, 1080, 60, 6.0, 2, "h264", "matroska")),
            allowed: COMPLETE,
            note: "",
        },
        Expect {
            name: "Skyforge clutch.webm",
            meta: Some((1280, 720, 30, 5.0, 1, "vp9", "webm")),
            allowed: COMPLETE,
            note: "",
        },
        Expect {
            name: "clip ąęść 試合.mp4",
            meta: Some((1280, 720, 30, 5.0, 2, "h264", "mp4")),
            allowed: COMPLETE,
            note: "Unicode name",
        },
        Expect {
            name: "no_audio.mp4",
            meta: Some((1280, 720, 30, 4.0, 0, "h264", "mp4")),
            allowed: COMPLETE,
            note: "no audio track",
        },
        Expect {
            name: "hevc.mp4",
            meta: Some((1920, 1080, 30, 4.0, 1, "hevc", "mp4")),
            allowed: COMPLETE,
            note: "indexed; not playable by the limited player",
        },
        Expect {
            name: "no_date.mp4",
            meta: Some((1280, 720, 30, 4.0, 1, "h264", "mp4")),
            allowed: COMPLETE,
            note: "no creation time",
        },
        Expect {
            name: "fragmented.mp4",
            meta: Some((1280, 720, 30, 5.0, 1, "h264", "mp4")),
            allowed: PARTIAL_OK,
            note: "fragmented: duration may be unknown",
        },
        Expect {
            name: "three_audio.mkv",
            meta: Some((1280, 720, 30, 5.0, 3, "h264", "matroska")),
            allowed: COMPLETE,
            note: "3 audio tracks",
        },
        Expect {
            name: "truncated_half.mp4",
            meta: None,
            allowed: BAD,
            note: "cut in half",
        },
        Expect {
            name: "truncated_header.mp4",
            meta: None,
            allowed: BAD,
            note: "first 2 KiB only",
        },
        Expect {
            name: "empty.mp4",
            meta: None,
            allowed: BAD,
            note: "zero bytes",
        },
        Expect {
            name: "garbage.mp4",
            meta: None,
            allowed: BAD,
            note: "random bytes",
        },
        Expect {
            name: "corrupt_middle.mp4",
            meta: Some((1280, 720, 30, 10.0, 1, "h264", "mp4")),
            allowed: COMPLETE,
            note: "damage inside the media data; container intact. Not detectable without decoding (by design, no full decode at index time)",
        },
    ]
}

// ---- bench-core ------------------------------------------------------------------------------------------------------------------------------

fn bench_core(args: &[String]) -> Res<J> {
    let corpus = PathBuf::from(arg(args, "--corpus").ok_or("--corpus required")?);
    let work = PathBuf::from(arg(args, "--work").ok_or("--work required")?);
    let bulk: usize = arg(args, "--bulk")
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let corpus = corpus.canonicalize()?;
    fresh_dir(&work)?;
    let (fp_before, nfiles, nbytes) = fingerprint(&corpus)?;
    let opts = ScanOptions::default();
    let mut result: Vec<(&str, J)> = Vec::new();

    // LIB-01: create, reopen, integrity
    let db1 = work.join("lib01").join("library.db");
    let t = Instant::now();
    let lib = Library::open(&db1)?;
    let create_ms = ms(t);
    let t = Instant::now();
    lib.close()?;
    let close_ms = ms(t);
    let mut reopen = Vec::new();
    for _ in 0..7 {
        let t = Instant::now();
        let l = Library::open(&db1)?;
        reopen.push(ms(t));
        l.close()?;
    }
    let l = Library::open(&db1)?;
    let t = Instant::now();
    let integ = l.integrity_check()?;
    let integ_ms = ms(t);
    result.push((
        "LIB-01",
        o(vec![
            ("create_ms", n(create_ms)),
            ("close_ms", n(close_ms)),
            ("reopen", stats(&reopen)),
            ("schema_version", i(l.schema_version()?)),
            ("integrity_ok", J::B(integ.is_ok())),
            ("integrity_ms", n(integ_ms)),
            ("db_bytes", i(db_files_bytes(&db1))),
        ]),
    ));
    l.close()?;

    // LIB-02: folders
    let db2 = work.join("lib02").join("library.db");
    let mut lib = Library::open(&db2)?;
    let mut add = Vec::new();
    let mut ids = Vec::new();
    for sub in ["games", "misc", "bad"] {
        let t = Instant::now();
        let f = lib.add_folder(&corpus.join(sub), true, None)?;
        add.push(o(vec![("folder", s(sub)), ("ms", n(ms(t)))]));
        ids.push(f.id);
    }
    let dup = lib.add_folder(&corpus.join("games"), true, None).is_err();
    let missing = lib
        .add_folder(&work.join("does-not-exist"), true, None)
        .is_err();
    for id in &ids {
        scan(&mut lib, *id, &opts)?;
    }
    let before_remove = lib.clip_count()?;
    let t = Instant::now();
    let removed = lib.remove_folder(ids[2])?;
    let remove_ms = ms(t);
    let (fp_mid, _, _) = fingerprint(&corpus)?;
    result.push((
        "LIB-02",
        o(vec![
            ("add_ms", J::A(add)),
            ("duplicate_refused", J::B(dup)),
            ("missing_folder_refused", J::B(missing)),
            ("clips_before_remove", i(before_remove)),
            ("remove_ms", n(remove_ms)),
            ("clips_removed", i(removed)),
            ("clips_after_remove", i(lib.clip_count()?)),
            ("files_unchanged_after_remove", J::B(fp_mid == fp_before)),
        ]),
    ));
    lib.close()?;

    // LIB-03 + LIB-07: real indexing of the corpus, metadata correctness
    let db3 = work.join("lib03").join("library.db");
    let mut lib = Library::open(&db3)?;
    let f = lib.add_folder(&corpus, true, None)?;
    let rep = scan(&mut lib, f.id, &opts)?;
    let rows = all_rows(&db3)?;
    let mut table = Vec::new();
    let mut mismatches = 0;
    for e in expectations() {
        let row = rows.iter().find(|r| r.file_name == e.name);
        let Some(r) = row else {
            mismatches += 1;
            table.push(o(vec![("file", s(e.name)), ("error", s("not indexed"))]));
            continue;
        };
        let mut problems: Vec<String> = Vec::new();
        if !e.allowed.contains(&r.meta_state) {
            problems.push(format!("state {:?} not in {:?}", r.meta_state, e.allowed));
        }
        if let Some((w, h, fps, secs, audio, vc, cont)) = e.meta {
            if r.width != Some(w) || r.height != Some(h) {
                problems.push(format!(
                    "resolution {:?}x{:?} != {w}x{h}",
                    r.width, r.height
                ));
            }
            if (r.fps_milli.is_some() || e.allowed == COMPLETE)
                && r.fps_milli.map(|v| (v as f64 / 1000.0).round() as i64) != Some(fps)
            {
                problems.push(format!("fps {:?} != {fps}", r.fps_milli));
            }
            if let Some(d) = r.duration_ms {
                if (d as f64 / 1000.0 - secs).abs() > 0.35 {
                    problems.push(format!("duration {d} ms != {secs} s"));
                }
            } else if e.allowed == COMPLETE {
                problems.push("duration missing".into());
            }
            if r.audio_tracks != Some(audio) {
                problems.push(format!("audio tracks {:?} != {audio}", r.audio_tracks));
            }
            if r.video_codec.as_deref() != Some(vc) {
                problems.push(format!("codec {:?} != {vc}", r.video_codec));
            }
            if r.container.as_deref() != Some(cont) {
                problems.push(format!("container {:?} != {cont}", r.container));
            }
        } else if r.width.is_some() || r.duration_ms.is_some() {
            problems.push("metadata present for a file that cannot have any".into());
        }
        if !problems.is_empty() {
            mismatches += 1;
        }
        table.push(o(vec![
            ("file", s(e.name)),
            ("state", s(format!("{:?}", r.meta_state))),
            ("duration_ms", r.duration_ms.map_or(J::Null, i)),
            ("recorded_ms", r.recorded_ms.map_or(J::Null, i)),
            ("audio_tracks", r.audio_tracks.map_or(J::Null, i)),
            ("note", s(e.note)),
            ("problems", J::A(problems.into_iter().map(J::S).collect())),
        ]));
    }
    let expected_names: Vec<&str> = expectations().iter().map(|e| e.name).collect();
    let unexpected: Vec<J> = rows
        .iter()
        .filter(|r| !expected_names.contains(&r.file_name.as_str()))
        .map(|r| s(r.file_name.clone()))
        .collect();
    result.push((
        "LIB-03",
        o(vec![
            ("scan", report_json(&rep)),
            ("indexed_clips", i(rows.len())),
            ("corpus_files", i(nfiles)),
            ("corpus_bytes", i(nbytes)),
            ("db_bytes", i(db_files_bytes(&db3))),
        ]),
    ));
    result.push((
        "LIB-07",
        o(vec![
            ("files_checked", i(table.len())),
            ("mismatches", i(mismatches)),
            ("unindexed_extras", J::A(unexpected)),
            ("table", J::A(table)),
        ]),
    ));
    // LIB-01 (persistence part): the indexed library survives close and reopen, and the WAL is truncated on close
    let clips_before_close = lib.clip_count()?;
    let folders_before_close = lib.list_folders()?.len();
    lib.close()?;
    let wal_bytes_after_close = {
        let mut p = db3.as_os_str().to_owned();
        p.push("-wal");
        file_len(Path::new(&p))
    };
    let lib = Library::open(&db3)?;
    result.push((
        "LIB-01b",
        o(vec![
            ("clips_before_close", i(clips_before_close)),
            ("clips_after_reopen", i(lib.clip_count()?)),
            ("folders_before_close", i(folders_before_close)),
            ("folders_after_reopen", i(lib.list_folders()?.len())),
            ("wal_bytes_after_close", i(wal_bytes_after_close)),
            ("integrity_ok", J::B(lib.integrity_check()?.is_ok())),
        ]),
    ));
    lib.close()?;

    // LIB-03b: bulk indexing + cancel latency on many small container-only files (valid headers, NOT decodable)
    let bulk_dir = work.join("bulk");
    let t = Instant::now();
    write_bulk(&bulk_dir, bulk)?;
    let write_ms = ms(t);
    let dbb = work.join("lib03b").join("library.db");
    let mut lib = Library::open(&dbb)?;
    let fb = lib.add_folder(&bulk_dir, true, None)?;
    let cancel = CancelToken::new();
    let cancel2 = cancel.clone();
    let cancel_at = Arc::new(std::sync::Mutex::new(None::<Instant>));
    let ca = Arc::clone(&cancel_at);
    let mut first = true;
    let mut cancel_opts = opts.clone();
    cancel_opts.progress_interval_ms = 0;
    let t = Instant::now();
    let rc = lib.scan_folder(fb.id, &cancel_opts, &cancel, &mut |p| {
        if first && p.files_seen >= 200 {
            first = false;
            if let Ok(mut g) = ca.lock() {
                *g = Some(Instant::now());
            }
            cancel2.cancel();
        }
    })?;
    let cancel_total_ms = ms(t); // whole cancelled scan, reported below
    let cancel_latency = cancel_at.lock().ok().and_then(|g| *g).map(ms);
    let after_cancel = lib.clip_count()?;
    let rfull = scan(&mut lib, fb.id, &opts)?;
    let rnone = scan(&mut lib, fb.id, &opts)?;
    result.push((
        "LIB-03b",
        o(vec![
            ("files_written", i(bulk)),
            ("write_ms", n(write_ms)),
            ("cancelled_scan", report_json(&rc)),
            ("cancel_to_return_ms", cancel_latency.map_or(J::Null, n)),
            ("cancelled_scan_total_ms", n(cancel_total_ms)),
            ("clips_after_cancel", i(after_cancel)),
            ("resumed_scan", report_json(&rfull)),
            (
                "files_per_second_full_scan",
                n(bulk as f64 / (rfull.elapsed_ms.max(1) as f64 / 1000.0)),
            ),
            ("rescan_unchanged", report_json(&rnone)),
            ("clips_total", i(lib.clip_count()?)),
            ("db_bytes", i(db_files_bytes(&dbb))),
        ]),
    ));
    lib.close()?;

    // LIB-04 / LIB-05 / LIB-06 on a copy (these tests change and move files; only the tool's own copy)
    let copy = work.join("copy");
    copy_tree(&corpus, &copy)?;
    let dbc = work.join("lib04").join("library.db");
    let mut lib = Library::open(&dbc)?;
    let root = lib.add_folder(&copy, true, None)?;
    let first = scan(&mut lib, root.id, &opts)?;
    let again = scan(&mut lib, root.id, &opts)?;
    // change one file (append bytes after the last box: size and mtime change), add one, delete one
    let victim = copy.join("games").join("Skyforge").join("Skyforge ace.mkv");
    let mut bytes = std::fs::read(&victim)?;
    bytes.extend_from_slice(&[0u8; 16]);
    std::fs::write(&victim, &bytes)?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&victim)?
        .set_modified(SystemTime::now() - Duration::from_secs(120))?;
    std::fs::copy(
        copy.join("misc").join("no_audio.mp4"),
        copy.join("misc").join("added_later.mp4"),
    )?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(copy.join("misc").join("added_later.mp4"))?
        .set_modified(SystemTime::now() - Duration::from_secs(120))?;
    std::fs::remove_file(copy.join("misc").join("hevc.mp4"))?;
    let changed = scan(&mut lib, root.id, &opts)?;
    let rows = all_rows(&dbc)?;
    let hevc_state = rows
        .iter()
        .find(|r| r.file_name == "hevc.mp4")
        .map(|r| r.state);
    result.push((
        "LIB-04",
        o(vec![
            ("first_scan", report_json(&first)),
            ("rescan_nothing_changed", report_json(&again)),
            ("rescan_1_changed_1_new_1_deleted", report_json(&changed)),
            ("deleted_file_state", s(format!("{hevc_state:?}"))),
            (
                "deleted_file_record_kept",
                J::B(hevc_state == Some(ClipState::Missing)),
            ),
            ("clips_total", i(rows.len())),
        ]),
    ));

    // LIB-05: overlapping folders on the same copy
    let inner = lib.add_folder(&copy.join("games"), true, None)?;
    let rin = scan(&mut lib, inner.id, &opts)?;
    let total_after = lib.clip_count()?;
    let rd = Reader::open(&dbc)?;
    let in_inner = rd.count(&ClipQuery {
        scope: library::query::FolderScope::single(inner.id),
        ..ClipQuery::default()
    })?;
    let in_root = rd.count(&ClipQuery {
        scope: library::query::FolderScope::single(root.id),
        ..ClipQuery::default()
    })?;
    let same_spelled_refused = lib
        .add_folder(&copy.join("games").join("..").join("games"), true, None)
        .is_err();
    let removed_inner = lib.remove_folder(inner.id)?;
    result.push((
        "LIB-05",
        o(vec![
            ("inner_scan", report_json(&rin)),
            ("clips_total_after_overlap", i(total_after)),
            ("clips_total_before_overlap", i(rows.len())),
            ("no_duplicates", J::B(total_after == rows.len() as i64)),
            ("clips_in_inner_view", i(in_inner)),
            ("clips_in_root_view", i(in_root)),
            (
                "same_folder_other_spelling_refused",
                J::B(same_spelled_refused),
            ),
            ("clips_dropped_when_inner_removed", i(removed_inner)),
            ("clips_after_inner_removed", i(lib.clip_count()?)),
        ]),
    ));

    // LIB-06: unavailable folder, then back
    let moved = work.join("copy-unplugged");
    std::fs::rename(&copy, &moved)?;
    let ru = scan(&mut lib, root.id, &opts)?;
    let rows_u = all_rows(&dbc)?;
    let all_unavailable = rows_u.iter().all(|r| r.state != ClipState::Available);
    let marked_unavailable = rows_u
        .iter()
        .filter(|r| r.state == ClipState::Unavailable)
        .count();
    let unavailable_kept = rows_u.len();
    std::fs::rename(&moved, &copy)?;
    let rb = scan(&mut lib, root.id, &opts)?;
    let rows_b = all_rows(&dbc)?;
    let states: BTreeMap<String, usize> = rows_b.iter().fold(BTreeMap::new(), |mut m, r| {
        *m.entry(r.state.label().to_string()).or_default() += 1;
        m
    });
    result.push((
        "LIB-06",
        o(vec![
            ("scan_while_unplugged", report_json(&ru)),
            (
                "outcome_is_folder_unavailable",
                J::B(matches!(ru.outcome, ScanOutcome::FolderUnavailable(_))),
            ),
            ("records_kept", i(unavailable_kept)),
            (
                "no_clip_still_available_none_deleted",
                J::B(all_unavailable && unavailable_kept == rows.len()),
            ),
            ("clips_marked_unavailable", i(marked_unavailable)),
            ("scan_after_return", report_json(&rb)),
            (
                "states_after_return",
                J::O(states.into_iter().map(|(k, v)| (k, i(v))).collect()),
            ),
            (
                "damaged_unsupported_listed_with_reason",
                J::B(
                    rows_b
                        .iter()
                        .filter(|r| {
                            matches!(r.meta_state, MetaState::Damaged | MetaState::Unsupported)
                        })
                        .all(|r| r.meta_error.is_some()),
                ),
            ),
        ]),
    ));
    lib.close()?;

    // LIB-15: the corpus itself is untouched after everything above
    let (fp_after, _, _) = fingerprint(&corpus)?;
    result.push((
        "LIB-15",
        o(vec![
            ("corpus_files", i(nfiles)),
            ("fingerprint_before", s(format!("{fp_before:016x}"))),
            ("fingerprint_after", s(format!("{fp_after:016x}"))),
            ("originals_unchanged", J::B(fp_before == fp_after)),
        ]),
    ));
    Ok(o(result))
}

/// Writes `count` small files with valid MP4/MKV/WebM headers (no decodable pictures) over a tree of folders.
fn write_bulk(dir: &Path, count: usize) -> Res<()> {
    use media_core::synth::{MkvTrack, Mp4Track, mkv, mp4};
    let old = SystemTime::now() - Duration::from_secs(3600);
    for k in 0..count {
        let sub = dir
            .join(format!("game-{:02}", k % 12))
            .join(format!("session-{:03}", k / 12 % 40));
        std::fs::create_dir_all(&sub)?;
        let data = match k % 5 {
            3 => mkv(
                "matroska",
                &[
                    MkvTrack::video(1, 11, "V_MPEG4/ISO/AVC", 1920, 1080, 60),
                    MkvTrack::audio(2, 22, "A_AAC", 2, 48_000),
                ],
                Some(30_000.0 + k as f64),
                None,
                1,
                60,
                16,
            ),
            4 => mkv(
                "webm",
                &[MkvTrack::video(1, 5, "V_VP9", 1280, 720, 30)],
                Some(10_000.0 + k as f64),
                None,
                1,
                30,
                33,
            ),
            _ => {
                let frames = 600 + (k % 3000) as u32;
                mp4(
                    &[
                        Mp4Track::video(1, b"avc1", 1920, 1080, 60, frames),
                        Mp4Track::audio(2, 2, 48_000, frames / 60 + 1),
                    ],
                    frames * 1000 / 60,
                    3_800_000_000 + (k as u32 % 1_000_000),
                    0,
                )
            }
        };
        let ext = ["mp4", "mp4", "mp4", "mkv", "webm"][k % 5];
        let p = sub.join(format!("clip_{k:06}.{ext}"));
        std::fs::write(&p, data)?;
        std::fs::OpenOptions::new()
            .write(true)
            .open(&p)?
            .set_modified(old)?;
    }
    Ok(())
}

// ---- bench-scale -----------------------------------------------------------------------------------------------------------------------------

fn query_suite(games: &[String], folder_ids: &[i64], now_ms: i64) -> Vec<(String, ClipQuery)> {
    let mut v: Vec<(String, ClipQuery)> = Vec::new();
    for sort in [
        SortKey::Date,
        SortKey::Size,
        SortKey::Name,
        SortKey::Duration,
    ] {
        for descending in [true, false] {
            v.push((
                format!("sort {sort:?} desc={descending}"),
                ClipQuery {
                    sort,
                    descending,
                    ..ClipQuery::default()
                },
            ));
        }
    }
    for g in games.iter().take(6) {
        v.push((
            format!("game {g}"),
            ClipQuery {
                game: GameFilter::Named(g.clone()),
                ..ClipQuery::default()
            },
        ));
    }
    v.push((
        "game none".into(),
        ClipQuery {
            game: GameFilter::NoGame,
            ..ClipQuery::default()
        },
    ));
    for f in folder_ids.iter().take(3) {
        v.push((
            format!("folder {f}"),
            ClipQuery {
                scope: library::query::FolderScope::single(*f),
                ..ClipQuery::default()
            },
        ));
    }
    v.push((
        "size 1-2 GB".into(),
        ClipQuery {
            min_size: Some(1_000_000_000),
            max_size: Some(2_000_000_000),
            ..ClipQuery::default()
        },
    ));
    v.push((
        "date last 30 days".into(),
        ClipQuery {
            date_from_ms: Some(now_ms - 30 * 86_400_000),
            ..ClipQuery::default()
        },
    ));
    v.push((
        "date 6-12 months ago".into(),
        ClipQuery {
            date_from_ms: Some(now_ms - 365 * 86_400_000),
            date_to_ms: Some(now_ms - 180 * 86_400_000),
            ..ClipQuery::default()
        },
    ));
    for t in ["a", "br", "0042", "zażółć", "skyforge_0"] {
        v.push((
            format!("search '{t}'"),
            ClipQuery {
                search: t.into(),
                ..ClipQuery::default()
            },
        ));
    }
    v.push((
        "combined game+size+date, sort size".into(),
        ClipQuery {
            sort: SortKey::Size,
            game: GameFilter::Named(games.first().cloned().unwrap_or_default()),
            min_size: Some(500_000_000),
            date_from_ms: Some(now_ms - 365 * 86_400_000),
            ..ClipQuery::default()
        },
    ));
    v.push((
        "available only".into(),
        ClipQuery {
            only_available: true,
            ..ClipQuery::default()
        },
    ));
    v
}

fn bench_scale(args: &[String]) -> Res<J> {
    let work = PathBuf::from(arg(args, "--work").ok_or("--work required")?);
    let seed: u64 = arg(args, "--seed")
        .and_then(|v| v.parse().ok())
        .unwrap_or(20_261_202);
    let sizes: Vec<usize> = arg(args, "--sizes")
        .unwrap_or_else(|| "1000,50000".into())
        .split(',')
        .filter_map(|x| x.trim().parse().ok())
        .collect();
    fresh_dir(&work)?;
    let mut out = Vec::new();
    for size in sizes {
        let dbp = work.join(format!("n{size}")).join("library.db");
        let mut lib = Library::open(&dbp)?;
        let t = Instant::now();
        fill_synthetic(
            &mut lib,
            &SynthSpec {
                clips: size,
                folders: 8,
                games: 20,
                no_game_pct: 15,
                seed,
            },
            r"C:\synthetic-root",
        )?;
        let fill_ms = ms(t);
        lib.close()?;
        let db_bytes = db_files_bytes(&dbp);

        // restart: open the library as a new process would (OS file cache is warm; a cold disk cache cannot be forced without elevation)
        let t = Instant::now();
        let lib = Library::open(&dbp)?;
        let open_ms = ms(t);
        let t = Instant::now();
        let rd = Reader::open(&dbp)?;
        let reader_open_ms = ms(t);
        let t = Instant::now();
        let first_page = rd.page(&ClipQuery::default(), 0, 60)?;
        let first_page_ms = ms(t);
        let t = Instant::now();
        let total = rd.count(&ClipQuery::default())?;
        let count_ms = ms(t);
        let t = Instant::now();
        let games: Vec<String> = rd.games()?.into_iter().filter_map(|g| g.0).collect();
        let folders = rd.folders()?;
        let facets_ms = ms(t);
        drop(lib);

        let now_ms = library::paths::now_ms();
        let suite = query_suite(
            &games,
            &folders.iter().map(|f| f.id).collect::<Vec<_>>(),
            now_ms,
        );
        // direct database time: count + first page, 5 repetitions per query (first one is the "first run" after open)
        let mut direct_first = Vec::new();
        let mut direct_all = Vec::new();
        let mut per_query = Vec::new();
        for (name, q) in &suite {
            let mut times = Vec::new();
            let mut matched = 0;
            for rep in 0..5 {
                let t = Instant::now();
                matched = rd.count(q)?;
                let rows = rd.page(q, 0, 60)?;
                let e = ms(t);
                if rows.len() > 60 {
                    return Err("page larger than requested".into());
                }
                if rep == 0 {
                    direct_first.push(e);
                }
                direct_all.push(e);
                times.push(e);
            }
            times.sort_by(|a, b| a.total_cmp(b));
            per_query.push(o(vec![
                ("query", s(name.clone())),
                ("matched", i(matched)),
                ("first_ms", n(times[0].max(0.0))),
                ("median_ms", n(pct(&times, 0.5))),
            ]));
        }
        // deep paging
        let mut deep = Vec::new();
        for off in [
            0i64,
            size as i64 / 4,
            size as i64 / 2,
            (size as i64).saturating_sub(60),
        ] {
            let t = Instant::now();
            let rows = rd.page(
                &ClipQuery {
                    sort: SortKey::Name,
                    descending: false,
                    ..ClipQuery::default()
                },
                off,
                60,
            )?;
            deep.push(o(vec![
                ("offset", i(off)),
                ("rows", i(rows.len())),
                ("ms", n(ms(t))),
            ]));
        }

        // end-to-end through the service (submit → response polled), as the UI uses it
        let svc = QueryService::start(&dbp, None)?;
        let mut e2e = Vec::new();
        let mut gen_no = 0u64;
        for (_, q) in &suite {
            for _ in 0..3 {
                gen_no += 1;
                let t = Instant::now();
                svc.submit(QueryRequest {
                    generation: gen_no,
                    query: Arc::new(q.clone()),
                    pages: vec![(0, 60)],
                    want_count: true,
                    want_facets: false,
                    ..QueryRequest::default()
                });
                loop {
                    if svc.poll().iter().any(|r| r.generation == gen_no) {
                        break;
                    }
                    if t.elapsed() > Duration::from_secs(30) {
                        return Err("query service did not answer within 30 s".into());
                    }
                    std::thread::sleep(Duration::from_micros(100));
                }
                e2e.push(ms(t));
            }
        }
        // a burst of 30 sort changes while the thread is busy: only the newest must be answered, nothing stale delivered afterwards
        let burst_start = gen_no + 1;
        let t = Instant::now();
        for k in 0..30u64 {
            gen_no += 1;
            let sort = [
                SortKey::Name,
                SortKey::Size,
                SortKey::Date,
                SortKey::Duration,
            ][(k % 4) as usize];
            svc.submit(QueryRequest {
                generation: gen_no,
                query: Arc::new(ClipQuery {
                    sort,
                    descending: k % 2 == 0,
                    ..ClipQuery::default()
                }),
                pages: vec![(0, 60)],
                want_count: true,
                want_facets: false,
                ..QueryRequest::default()
            });
        }
        let mut seen: Vec<u64> = Vec::new();
        while !seen.contains(&gen_no) && t.elapsed() < Duration::from_secs(30) {
            seen.extend(svc.poll().into_iter().map(|r| r.generation));
            std::thread::sleep(Duration::from_micros(200));
        }
        let burst_ms = ms(t);
        std::thread::sleep(Duration::from_millis(150));
        seen.extend(svc.poll().into_iter().map(|r| r.generation));
        let (executed, dropped) = svc.counters();
        let ordered = seen.windows(2).all(|w| w[0] < w[1]);
        let stale_after_latest = seen.iter().any(|g| *g > gen_no);

        let mut all_sorted = direct_all.clone();
        all_sorted.sort_by(|a, b| a.total_cmp(b));
        out.push(o(vec![
            ("clips", i(size)),
            ("synthetic_fill_ms", n(fill_ms)),
            ("db_bytes", i(db_bytes)),
            ("reopen_library_ms", n(open_ms)),
            ("open_reader_ms", n(reader_open_ms)),
            ("first_page_after_open_ms", n(first_page_ms)),
            ("first_page_rows", i(first_page.len())),
            ("count_all_ms", n(count_ms)),
            ("total_rows", i(total)),
            ("facets_games_folders_ms", n(facets_ms)),
            ("db_count_plus_page_first_run", stats(&direct_first)),
            ("db_count_plus_page_all_runs", stats(&direct_all)),
            ("max_db_ms", n(pct(&all_sorted, 1.0))),
            ("deep_paging_sorted_by_name", J::A(deep)),
            ("service_end_to_end", stats(&e2e)),
            (
                "burst_30_requests",
                o(vec![
                    ("first_generation", i(burst_start)),
                    ("last_generation", i(gen_no)),
                    ("wall_ms", n(burst_ms)),
                    (
                        "answered_generations",
                        J::A(
                            seen.iter()
                                .filter(|g| **g >= burst_start)
                                .map(|g| i(*g))
                                .collect(),
                        ),
                    ),
                    ("executed_total", i(executed)),
                    ("dropped_stale_total", i(dropped)),
                    ("responses_in_order", J::B(ordered)),
                    ("response_newer_than_latest", J::B(stale_after_latest)),
                ]),
            ),
            ("queries", J::A(per_query)),
        ]));
    }
    Ok(o(vec![("sizes", J::A(out)), ("seed", i(seed))]))
}

fn gen_db(args: &[String]) -> Res<J> {
    let db = PathBuf::from(arg(args, "--db").ok_or("--db required")?);
    let count: usize = arg(args, "--n")
        .and_then(|v| v.parse().ok())
        .ok_or("--n required")?;
    let seed: u64 = arg(args, "--seed")
        .and_then(|v| v.parse().ok())
        .unwrap_or(20_261_202);
    if db.exists() {
        return Err(format!("{} exists; refusing to overwrite", db.display()).into());
    }
    let mut lib = Library::open(&db)?;
    let t = Instant::now();
    fill_synthetic(
        &mut lib,
        &SynthSpec {
            clips: count,
            folders: 8,
            games: 20,
            no_game_pct: 15,
            seed,
        },
        r"C:\synthetic-root",
    )?;
    let fill = ms(t);
    let mut org = Vec::new();
    if args.iter().any(|a| a == "--org") {
        let t = Instant::now();
        // deterministic organisation data by list position: 8 tags (about 18 % of the clips each), 6 collections, a note on every 20th clip
        let rd = Reader::open(&db)?;
        let mut all = Vec::new();
        let mut off = 0;
        loop {
            let page = rd.page(&ClipQuery::default(), off, 1000)?;
            if page.is_empty() {
                break;
            }
            off += page.len() as i64;
            all.extend(page.into_iter().map(|c| c.id));
        }
        let tags: Vec<_> = (1..=8)
            .map(|k| lib.get_or_create_tag(&format!("Tag {k}")))
            .collect::<Result<_, _>>()?;
        let cols: Vec<_> = (1..=6)
            .map(|k| lib.create_collection(&format!("Kolekcja {k}")))
            .collect::<Result<_, _>>()?;
        for (k, t) in tags.iter().enumerate() {
            let ids: Vec<i64> = all
                .iter()
                .enumerate()
                .filter(|(pos, _)| (pos * 7 + k + 1) % 11 < 2)
                .map(|(_, id)| *id)
                .collect();
            for chunk in ids.chunks(library::organize::MAX_BULK) {
                lib.assign_tag(chunk, t.id, true)?;
            }
        }
        for (k, c) in cols.iter().enumerate() {
            let ids: Vec<i64> = all
                .iter()
                .enumerate()
                .filter(|(pos, _)| (pos + 1) % (k + 10) == 0)
                .map(|(_, id)| *id)
                .collect();
            for chunk in ids.chunks(library::organize::MAX_BULK) {
                lib.collection_members(c.id, chunk, true)?;
            }
        }
        for (pos, id) in all.iter().enumerate() {
            if (pos + 1) % 20 == 0 {
                lib.set_note(*id, &format!("notatka do klipu {pos}: boss"))?;
            }
        }
        org.push(("org_seed_ms", n(ms(t))));
        org.push(("tags", i(tags.len())));
        org.push(("collections", i(cols.len())));
    }
    lib.close()?;
    let mut out = vec![
        ("db", s(db.display().to_string())),
        ("clips", i(count)),
        ("fill_ms", n(fill)),
        ("db_bytes", i(db_files_bytes(&db))),
    ];
    out.extend(org);
    Ok(o(out))
}

/// Stores a smart collection (an isolated database only; used to prepare a window scenario). The rule text is the compact form of
/// `library::rules::Rule::encode`; it is decoded and validated first, so nothing unreadable is ever stored.
fn seed_smart(args: &[String]) -> Res<J> {
    let db = PathBuf::from(arg(args, "--db").ok_or("--db required")?);
    let name = arg(args, "--name").ok_or("--name required")?;
    let text = arg(args, "--rule").ok_or("--rule required")?;
    let rule = library::rules::Rule::decode(&text).map_err(|e| e.to_string())?;
    let store = library::views::ViewStore::open(&db)?;
    let spec = library::views::ViewSpec {
        name: name.clone(),
        smart: true,
        rule: Some(rule),
        ..library::views::ViewSpec::default()
    };
    let id = store.save(&spec)?;
    Ok(o(vec![("id", i(id)), ("name", s(name))]))
}

/// Creates `n` hard links to the real corpus files (no data is copied) below `out`, spread over six game folders, then adds those folders to a new
/// library (default game = folder name) and indexes them with the real scanner. The files are real MP4/MKV/WebM files (including damaged ones), so
/// thumbnails, metadata and states are real; only the file contents repeat.
fn make_real_library(args: &[String]) -> Res<J> {
    let corpus = PathBuf::from(arg(args, "--corpus").ok_or("--corpus required")?).canonicalize()?;
    let out = PathBuf::from(arg(args, "--links").ok_or("--links required")?);
    let libdir = PathBuf::from(arg(args, "--library-dir").ok_or("--library-dir required")?);
    let count: usize = arg(args, "--n")
        .and_then(|v| v.parse().ok())
        .ok_or("--n required")?;
    fresh_dir(&out)?;
    fresh_dir(&libdir)?;
    let mut sources: Vec<PathBuf> = Vec::new();
    fn collect(d: &Path, v: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for e in std::fs::read_dir(d)? {
            let e = e?;
            if e.file_type()?.is_dir() {
                collect(&e.path(), v)?;
            } else if library::paths::is_supported_name(&e.file_name().to_string_lossy()) {
                v.push(e.path());
            }
        }
        Ok(())
    }
    collect(&corpus, &mut sources)?;
    sources.sort();
    if sources.is_empty() {
        return Err("no media files in the corpus".into());
    }
    const GAMES: [&str; 6] = [
        "Brickfall",
        "Skyforge",
        "Aurora Trials",
        "Deep Orbit",
        "Frostline",
        "Gearhaven",
    ];
    let t = Instant::now();
    let (mut linked, mut copied) = (0usize, 0usize);
    for k in 0..count {
        let src = &sources[k % sources.len()];
        let ext = src
            .extension()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_default();
        let dir = out
            .join(GAMES[k % GAMES.len()])
            .join(format!("session-{:03}", k / GAMES.len() / 25));
        std::fs::create_dir_all(&dir)?;
        let dst = dir.join(format!("clip_{k:06}.{ext}"));
        if std::fs::hard_link(src, &dst).is_ok() {
            linked += 1;
        } else {
            std::fs::copy(src, &dst)?;
            copied += 1;
        }
    }
    let link_ms = ms(t);
    let db = libdir.join("library.db");
    let mut lib = Library::open(&db)?;
    let opts = ScanOptions::default();
    let mut scans = Vec::new();
    let t = Instant::now();
    for g in GAMES {
        let f = lib.add_folder(&out.join(g), true, Some(g))?;
        lib.set_folder_default_game(f.id, Some(g))?;
        scans.push(o(vec![
            ("folder", s(g)),
            ("scan", report_json(&scan(&mut lib, f.id, &opts)?)),
        ]));
    }
    let index_ms = ms(t);
    let total = lib.clip_count()?;
    lib.close()?;
    Ok(o(vec![
        ("links_requested", i(count)),
        ("hard_links", i(linked)),
        ("copies_fallback", i(copied)),
        ("distinct_source_files", i(sources.len())),
        ("link_ms", n(link_ms)),
        ("real_indexing_wall_ms_all_folders", n(index_ms)),
        ("clips_indexed", i(total)),
        ("db_bytes", i(db_files_bytes(&db))),
        ("scans", J::A(scans)),
    ]))
}

fn hold(args: &[String]) -> Res<J> {
    let db = PathBuf::from(arg(args, "--db").ok_or("--db required")?);
    let secs: u64 = arg(args, "--secs")
        .and_then(|v| v.parse().ok())
        .unwrap_or(10);
    let lib = Library::open(&db)?;
    let svc = QueryService::start(&db, None)?;
    svc.submit(QueryRequest {
        generation: 1,
        query: Arc::new(ClipQuery::default()),
        pages: vec![(0, 60)],
        want_count: true,
        want_facets: true,
        ..QueryRequest::default()
    });
    let t = Instant::now();
    while svc.poll().is_empty() && t.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("READY pid={}", std::process::id());
    std::thread::sleep(Duration::from_secs(secs));
    drop(svc);
    lib.close()?;
    Ok(o(vec![("held_s", i(secs))]))
}

// ---- probe-files (LIB-27: read-only metadata inspection of externally recorded clips) -----------------------------------------------------

/// Lists the box types (and sizes) found between `start` and `end` of an ISO base media file, descending into a few well-known containers.
/// Reads headers only (seek + 16 bytes per box); never reads media payload. Bounded by `budget` entries.
fn list_boxes(
    f: &mut std::fs::File,
    start: u64,
    end: u64,
    depth: u32,
    budget: &mut u32,
    out: &mut Vec<J>,
) -> Res<()> {
    use std::io::{Read, Seek, SeekFrom};
    let mut pos = start;
    while pos.checked_add(8).is_some_and(|p| p <= end) && *budget > 0 {
        f.seek(SeekFrom::Start(pos))?;
        let mut h = [0u8; 16];
        let got = f.read(&mut h)?;
        if got < 8 {
            break;
        }
        let mut size = u64::from(u32::from_be_bytes([h[0], h[1], h[2], h[3]]));
        let kind = String::from_utf8_lossy(&h[4..8])
            .chars()
            .map(|c| if c.is_ascii_graphic() { c } else { '?' })
            .collect::<String>();
        let mut hdr = 8u64;
        if size == 1 {
            if got < 16 {
                break;
            }
            size = u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]);
            hdr = 16;
        } else if size == 0 {
            size = end - pos;
        }
        if size < hdr || pos.checked_add(size).is_none_or(|e| e > end) {
            out.push(o(vec![
                ("depth", i(depth)),
                ("type", s(kind)),
                ("size", i(size)),
                ("note", s("size outside parent; listing stopped")),
            ]));
            break;
        }
        *budget -= 1;
        out.push(o(vec![
            ("depth", i(depth)),
            ("type", s(kind.clone())),
            ("size", i(size)),
        ]));
        if depth < 3 && matches!(kind.as_str(), "moov" | "trak" | "mdia" | "udta" | "minf") {
            list_boxes(f, pos + hdr, pos + size, depth + 1, budget, out)?;
        } else if kind == "keys" && size <= 4096 {
            // QuickTime `keys` box: version/flags(4) entry_count(4) then entries of size(4) namespace(4) name. Names are the schema, not values.
            let mut body = vec![0u8; usize::try_from(size - hdr)?];
            f.seek(SeekFrom::Start(pos + hdr))?;
            f.read_exact(&mut body)?;
            let mut names = Vec::new();
            let mut p = 8usize;
            while p + 8 <= body.len() && names.len() < 64 {
                let sz = usize::try_from(u32::from_be_bytes([
                    body[p],
                    body[p + 1],
                    body[p + 2],
                    body[p + 3],
                ]))?;
                if sz < 8 || p + sz > body.len() {
                    break;
                }
                names.push(s(String::from_utf8_lossy(&body[p + 8..p + sz]).into_owned()));
                p += sz;
            }
            out.push(o(vec![
                ("depth", i(depth + 1)),
                ("type", s("keys-names")),
                ("names", J::A(names)),
            ]));
        } else if depth < 5 && matches!(kind.as_str(), "meta" | "ilst") {
            // `meta` is a full box (4 bytes of version/flags before its children); only box types and sizes are listed, never their contents.
            let skip = if kind == "meta" { 4 } else { 0 };
            list_boxes(f, pos + hdr + skip, pos + size, depth + 1, budget, out)?;
        }
        pos += size;
    }
    Ok(())
}

/// `probe-files --list FILE --out FILE`: probes every path in the list read-only. Output is labelled `clip-N`; no path or file name is written.
fn probe_files(args: &[String]) -> Res<J> {
    let list = arg(args, "--list").ok_or("--list FILE required")?;
    let text = std::fs::read_to_string(&list)?;
    let limits = media_core::ProbeLimits::default();
    let mut clips = Vec::new();
    for (idx, line) in text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .enumerate()
    {
        let path = Path::new(line);
        let label = format!("clip-{}", idx + 1);
        let size = std::fs::metadata(path)?.len();
        let t = Instant::now();
        let probed = media_core::probe_file(path, &limits, None);
        let probe_ms = t.elapsed().as_secs_f64() * 1000.0;
        let quick = media_core::quick_check_file(path);
        let mut boxes = Vec::new();
        {
            let mut f = std::fs::File::open(path)?;
            let mut budget = 400u32;
            list_boxes(&mut f, 0, size, 0, &mut budget, &mut boxes)?;
        }
        let meta = match &probed {
            Ok(m) => {
                let v = m.video.as_ref();
                let audio: Vec<J> = m
                    .audio
                    .iter()
                    .map(|a| {
                        o(vec![
                            ("ordinal", i(a.ordinal)),
                            ("container_track_id", i(a.container_track_id)),
                            ("identity", s(a.identity.as_str())),
                            ("codec", s(a.codec.clone())),
                            ("channels", a.channels.map_or(J::Null, i)),
                            ("sample_rate", a.sample_rate.map_or(J::Null, i)),
                            ("language", a.language.clone().map_or(J::Null, s)),
                            ("name", a.name.clone().map_or(J::Null, s)),
                        ])
                    })
                    .collect();
                o(vec![
                    ("container", s(m.container.as_str())),
                    ("state", s(format!("{:?}", m.state()))),
                    ("duration_ms", m.duration_ms.map_or(J::Null, i)),
                    ("recorded_in_container", J::B(m.recorded_ms.is_some())),
                    ("video_track_count", i(m.video_track_count)),
                    ("video_codec", v.map_or(J::Null, |v| s(v.codec.clone()))),
                    ("width", v.and_then(|v| v.width).map_or(J::Null, i)),
                    ("height", v.and_then(|v| v.height).map_or(J::Null, i)),
                    (
                        "fps_nominal",
                        v.and_then(|v| v.fps_nominal_milli)
                            .map_or(J::Null, |f| n(f64::from(f) / 1000.0)),
                    ),
                    (
                        "timing",
                        s(v.map_or_else(|| "none".to_string(), |v| format!("{:?}", v.timing))),
                    ),
                    ("audio_track_count", i(audio.len())),
                    ("audio_mapping_ambiguous", J::B(m.audio_mapping_ambiguous())),
                    ("audio", J::A(audio)),
                    ("tracks_truncated", J::B(m.tracks_truncated)),
                    (
                        "notes",
                        J::A(m.notes.iter().map(|x| s(x.clone())).collect()),
                    ),
                ])
            }
            Err(e) => o(vec![("error", s(format!("{e}")))]),
        };
        clips.push(o(vec![
            ("label", s(label)),
            ("size_bytes", i(size)),
            ("probe_ms", n(probe_ms)),
            (
                "structural_precheck",
                s(match &quick {
                    Ok(k) => format!("ok:{}", k.as_str()),
                    Err(e) => format!("fail:{e}"),
                }),
            ),
            ("meta", meta),
            ("boxes", J::A(boxes)),
        ]));
    }
    Ok(o(vec![("clips", J::A(clips))]))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map_or("", String::as_str);
    let res = match cmd {
        "probe-files" => probe_files(&args),
        "bench-core" => bench_core(&args),
        "bench-scale" => bench_scale(&args),
        "gen-db" => gen_db(&args),
        "seed-smart" => seed_smart(&args),
        "make-real-library" => make_real_library(&args),
        "hold" => hold(&args),
        _ => {
            eprintln!(
                "usage: mf-libtool bench-core|bench-scale|gen-db|hold ... (see the header of the source file)"
            );
            std::process::exit(2);
        }
    };
    match res {
        Ok(j) => {
            let mut text = String::new();
            j.render(&mut text, 0);
            if let Some(path) = arg(&args, "--out") {
                if let Err(e) = std::fs::write(&path, &text) {
                    eprintln!("cannot write {path}: {e}");
                    std::process::exit(1);
                }
                println!("written {path}");
            } else {
                println!("{text}");
            }
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}
