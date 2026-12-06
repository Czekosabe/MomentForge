//! Headless driver of the editor flow for scenarios and measurements (Task 013). Every command prints one JSON document on stdout; the exit code is
//! 0 on success, 1 on a refused/failed operation (the JSON says why), 2 on bad arguments.
//!
//!   mf-edittool scan  --ffmpeg-dir D --input F
//!   mf-edittool plan  --ffmpeg-dir D --input F --range 0:60000-... [--policy cover|inside] [--separate] [--exclude track:3] [--bake track:2] [--mute track:2]
//!   mf-edittool save  ... same as plan ... --out-dir O [--name N]... [--accept-inexact]
//!   mf-edittool recover --registry-dir R [--remove-abandoned]       (what an interrupted save left behind; removal only with the flag)
//!   mf-edittool exact-plan ... same ranges/tracks ... [--encoder nvenc|mf] [--quality N] [--gain track:N=0.5 --bake track:N]
//!   mf-edittool exact-save ... same as exact-plan ... --out-dir O [--name N]... [--cancel-after-ms T]   (re-encodes: H.264 + AAC)
//!
//!   mf-edittool export-plan ... [--whole] [--container mp4|mkv] [--codec h264|hevc] [--resolution source|1080|720|480|360] [--fps source|60|30]
//!                             [--mode quality|bitrate|size] [--profile high|balanced|compact] [--video-kbps N] [--limit "25 MB"] [--audio-kbps N]
//!                             [--audio-kbps-track id=N] [--max-attempts N] [--encoder auto|nvenc|mf]     (the export model: prints the plan, writes nothing)
//!   mf-edittool export      ... same as export-plan ... --out-dir O [--name N]... [--cancel-after-ms T]   (writes, MEASURES, verifies, publishes)
//!
//! Ranges are `startMs-endMs` (milliseconds of the container timeline), repeatable.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::time::Instant;

use edit_core::edl::{Document, SaveMode, SourceRef};
use edit_core::exact::plan_exact_save;
use edit_core::fastcut::SnapPolicy;
use edit_core::plan::{FastSavePlan, plan_fast_save};
use edit_core::recovery::Registry;
use edit_core::savesafe::{CancelToken, default_output_name};
use edit_core::time::Time;
use editor::describe::{blocker_text, plan_text, save_error_text};
use editor::exact::{ExactEncoder, ExactSettings, HelperTools, exact_save, planned_format};
use editor::isolated::{Isolation, helper_next_to_exe};
use editor::save::{fast_save, fast_save_isolated, open_for_edit, open_for_edit_isolated};
use export_core::plan::{FileInput, TrackInput};
use export_core::request::ExportRequest;
use player_ffmpeg::mux::StreamKind;
use player_ffmpeg::{Ffmpeg, FfmpegOptions, HwMode};

struct Args {
    cmd: String,
    ffmpeg_dir: PathBuf,
    input: PathBuf,
    ranges: Vec<(i64, i64)>,
    /// Ranges given as exact fractions of a second (`--range-exact N/D-N/D`): what the window's own model holds, with no rounding to milliseconds.
    ranges_exact: Vec<(Time, Time)>,
    policy: SnapPolicy,
    separate: bool,
    exclude: Vec<String>,
    bake: Vec<String>,
    mute: Vec<String>,
    out_dir: Option<PathBuf>,
    names: Vec<String>,
    accept_inexact: bool,
    encoder: ExactEncoder,
    quality: u8,
    gains: Vec<(String, f32)>,
    cancel_after_ms: Option<u64>,
    /// xport-verify: an existing file to check against the plan of the request (nothing is written)
    verify_file: Option<PathBuf>,
    /// xport: cancel as soon as the validation of the written file starts (OUT-CANCEL-01)
    cancel_at_validation: bool,
    print_args: bool,
    registry_dir: Option<PathBuf>,
    remove_abandoned: bool,
    whole: bool,
    in_process: bool,
    experimental: bool,
    export_opts: Vec<(String, String)>,
}

fn parse() -> Result<Args, String> {
    // `--args-file FILE` is replaced by the lines of FILE (one argument per line; empty lines and lines starting with `#` are skipped): the serialized
    // request of the window (MF_EXPORT_TRACE_DIR) replays through the same code without clicking
    let mut expanded: Vec<String> = Vec::new();
    let mut raw = std::env::args().skip(1);
    while let Some(t) = raw.next() {
        if t == "--args-file" {
            let f = raw.next().ok_or("--args-file needs a file")?;
            let text = std::fs::read_to_string(&f).map_err(|e| format!("{f}: {e}"))?;
            expanded.extend(
                text.lines()
                    .map(str::trim_end)
                    .filter(|l| !l.is_empty() && !l.starts_with('#'))
                    .map(str::to_string),
            );
        } else {
            expanded.push(t);
        }
    }
    let mut it = expanded.into_iter();
    let cmd = it.next().ok_or("missing command (scan|plan|save)")?;
    let mut a = Args {
        cmd,
        ffmpeg_dir: PathBuf::new(),
        input: PathBuf::new(),
        ranges: vec![],
        ranges_exact: vec![],
        policy: SnapPolicy::Cover,
        separate: false,
        exclude: vec![],
        bake: vec![],
        mute: vec![],
        out_dir: None,
        names: vec![],
        accept_inexact: false,
        encoder: ExactEncoder::Nvenc,
        quality: 21,
        gains: vec![],
        cancel_after_ms: None,
        verify_file: None,
        cancel_at_validation: false,
        print_args: false,
        registry_dir: None,
        remove_abandoned: false,
        whole: false,
        in_process: false,
        experimental: false,
        export_opts: vec![],
    };
    while let Some(k) = it.next() {
        let mut val = || it.next().ok_or_else(|| format!("{k} needs a value"));
        match k.as_str() {
            "--ffmpeg-dir" => a.ffmpeg_dir = PathBuf::from(val()?),
            "--input" => a.input = PathBuf::from(val()?),
            "--range" => {
                let v = val()?;
                let (s, e) = v.split_once('-').ok_or("range is startMs-endMs")?;
                a.ranges.push((
                    s.parse().map_err(|_| "bad range start")?,
                    e.parse().map_err(|_| "bad range end")?,
                ));
            }
            "--range-exact" => {
                let v = val()?;
                let frac = |s: &str| -> Result<Time, String> {
                    let (n, d) = s.split_once('/').ok_or("exact time is N/D (seconds)")?;
                    Time::new(
                        n.parse().map_err(|_| "bad numerator")?,
                        d.parse().map_err(|_| "bad denominator")?,
                    )
                    .map_err(|e| e.to_string())
                };
                // N/D-N/D: the separator is the '-' that follows a '/'-fraction (numerators are not negative)
                let (s, e) = v.split_once('-').ok_or("range is N/D-N/D")?;
                a.ranges_exact.push((frac(s)?, frac(e)?));
            }
            "--policy" => {
                a.policy = match val()?.as_str() {
                    "cover" => SnapPolicy::Cover,
                    "inside" => SnapPolicy::Inside,
                    o => return Err(format!("unknown policy {o}")),
                }
            }
            "--separate" => a.separate = true,
            "--exclude" => a.exclude.push(val()?),
            "--bake" => a.bake.push(val()?),
            "--mute" => a.mute.push(val()?),
            "--out-dir" => a.out_dir = Some(PathBuf::from(val()?)),
            "--name" => a.names.push(val()?),
            "--accept-inexact" => a.accept_inexact = true,
            "--encoder" => {
                let v = val()?;
                a.encoder = match v.as_str() {
                    "nvenc" => ExactEncoder::Nvenc,
                    "mf" => ExactEncoder::MediaFoundation,
                    // `auto` is for the export commands only: the capability table picks the encoder
                    "auto" => ExactEncoder::Nvenc,
                    o => return Err(format!("unknown encoder '{o}' (auto|nvenc|mf)")),
                };
                a.export_opts.push((k.clone(), v));
            }
            "--whole" => a.whole = true,
            "--in-process" => a.in_process = true,
            "--experimental-capabilities" => a.experimental = true,
            "--container" | "--codec" | "--resolution" | "--fps" | "--mode" | "--profile"
            | "--video-kbps" | "--limit" | "--audio-kbps" | "--audio-kbps-track"
            | "--max-attempts" | "--preset" | "--audio-mode" | "--scenario" | "--streams"
            | "--view-start" | "--view-span" | "--width-px" | "--clip-end" | "--cache-bytes"
            | "--delay-ms" => {
                let v = val()?;
                a.export_opts.push((k.clone(), v));
            }
            "--quality" => a.quality = val()?.parse().map_err(|_| "bad --quality")?,
            "--gain" => {
                let v = val()?;
                let (t, g) = v.split_once('=').ok_or("--gain needs track=value")?;
                a.gains
                    .push((t.to_string(), g.parse().map_err(|_| "bad gain")?));
            }
            "--print-args" => a.print_args = true,
            "--registry-dir" => a.registry_dir = Some(PathBuf::from(val()?)),
            "--remove-abandoned" => a.remove_abandoned = true,
            "--verify-file" => a.verify_file = Some(PathBuf::from(val()?)),
            "--cancel-at-validation" => a.cancel_at_validation = true,
            "--cancel-after-ms" => {
                a.cancel_after_ms = Some(val()?.parse().map_err(|_| "bad --cancel-after-ms")?)
            }
            o => return Err(format!("unknown argument {o}")),
        }
    }
    if a.cmd == "caps" {
        if a.ffmpeg_dir.as_os_str().is_empty() {
            return Err("--ffmpeg-dir is required".into());
        }
    } else if a.cmd != "recover"
        && (a.ffmpeg_dir.as_os_str().is_empty() || a.input.as_os_str().is_empty())
    {
        return Err("--ffmpeg-dir and --input are required".into());
    }
    Ok(a)
}

fn esc(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn ms(t: Time) -> String {
    // exact value as a fraction plus milliseconds for reading
    format!(
        "{{\"exact\":\"{}/{}\",\"ms\":{:.3}}}",
        t.numer(),
        t.denom(),
        (t.numer() as f64 / t.denom() as f64) * 1000.0
    )
}

fn plan_json(p: &FastSavePlan) -> String {
    let segs: Vec<String> = p
        .segments()
        .map(|s| {
            let c = &s.cut;
            format!(
                "{{\"range_id\":{},\"video_packets\":[{},{}],\"first\":{},\"end\":{},\"start_delta\":{},\"end_delta\":{},\"lead_in_frames\":{},\"tail_frames\":{},\"out_start\":{},\"audio\":[{}]}}",
                s.range_id.0,
                c.video.first_packet,
                c.video.end_packet,
                ms(c.video.first_pts),
                ms(c.video.end),
                ms(c.start_delta),
                ms(c.end_delta),
                c.lead_in_frames,
                c.tail_frames,
                ms(s.out_start),
                s.audio
                    .iter()
                    .map(|a| format!("{{\"id\":{},\"packets\":[{},{}],\"start_gap\":{},\"end_overshoot\":{}}}", esc(&a.id), a.first_packet, a.end_packet, a.start_gap.map_or("null".into(), ms), a.end_overshoot.map_or("null".into(), ms)))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        })
        .collect();
    format!(
        "{{\"exact\":{},\"files\":{},\"tracks\":[{}],\"segments\":[{}]}}",
        p.exact,
        p.files.len(),
        p.tracks
            .iter()
            .map(|t| esc(t))
            .collect::<Vec<_>>()
            .join(","),
        segs.join(",")
    )
}

fn open_registry(a: &Args) -> Result<Option<Registry>, String> {
    a.registry_dir
        .as_ref()
        .map(|d| Registry::open(d).map_err(|e| format!("cannot open the job registry: {e}")))
        .transpose()
}

/// `recover`: what interrupted saves left behind; removal of provably-own leftovers only with `--remove-abandoned`.
fn run_recover(a: &Args) -> Result<(String, bool), String> {
    let reg = open_registry(a)?.ok_or("--registry-dir is required for recover")?;
    let findings = editor::jobs::find_unfinished(&reg);
    let items: Vec<String> = findings
        .iter()
        .map(|f| {
            let kind = match f {
                edit_core::recovery::Finding::Active(_) => "active",
                edit_core::recovery::Finding::Stale(_) => "stale",
                edit_core::recovery::Finding::Abandoned { .. } => "abandoned",
                edit_core::recovery::Finding::Ambiguous { .. } => "ambiguous",
            };
            format!(
                "{{\"kind\":\"{kind}\",\"text\":{}}}",
                esc(&editor::jobs::describe(f))
            )
        })
        .collect();
    let r = editor::jobs::clean_unfinished(&reg, &findings, a.remove_abandoned);
    let removed: Vec<String> = r
        .removed_files
        .iter()
        .map(|p| esc(&p.to_string_lossy()))
        .collect();
    let kept: Vec<String> = r
        .kept
        .iter()
        .map(|(p, why)| {
            format!(
                "{{\"path\":{},\"why\":{}}}",
                esc(&p.to_string_lossy()),
                esc(why)
            )
        })
        .collect();
    Ok((
        format!(
            "{{\"command\":\"recover\",\"findings\":[{}],\"removed_files\":[{}],\"removed_entries\":{},\"active\":{},\"kept\":[{}]}}",
            items.join(","),
            removed.join(","),
            r.removed_entries,
            r.active,
            kept.join(",")
        ),
        true,
    ))
}

fn run(a: &Args) -> Result<(String, bool), String> {
    if a.cmd == "recover" {
        return run_recover(a);
    }
    if a.cmd == "caps" {
        return run_caps(a);
    }
    if a.cmd == "thumbs" {
        return run_thumbs(a);
    }
    if a.cmd == "waves" {
        return run_waves(a);
    }
    let t0 = Instant::now();
    let ff = Ffmpeg::load(&FfmpegOptions {
        dir: a.ffmpeg_dir.clone(),
        hw: HwMode::Software,
    })?;
    let t_load = t0.elapsed();
    let t1 = Instant::now();
    let never = || false;
    // the source file is read by the media helper process unless `--in-process` asks for the old path (comparison measurements only)
    let iso = if a.in_process || a.cmd == "recover" {
        None
    } else {
        let helper = helper_next_to_exe()
            .ok_or("mf-mediahelper.exe was not found next to mf-edittool.exe (pass --in-process only to compare)")?;
        let dir =
            std::fs::canonicalize(&a.ffmpeg_dir).map_err(|e| format!("ffmpeg folder: {e}"))?;
        Some(Isolation::new_verified(&helper, dir)?)
    };
    let opened = match &iso {
        Some(i) => open_for_edit_isolated(i, &a.input, &never)?,
        None => open_for_edit(&ff, &a.input, &never)?,
    };
    let t_scan = t1.elapsed();
    let prep = &opened.prepared;
    if a.cmd == "scan" {
        let v = prep.video_scan();
        let streams: Vec<String> = prep
            .scan
            .streams
            .iter()
            .map(|s| {
                let kind = match s.kind {
                    StreamKind::Video => "video".to_string(),
                    StreamKind::Audio => "audio".to_string(),
                    StreamKind::Other(n) => format!("other({n})"),
                };
                format!(
                    "{{\"index\":{},\"kind\":{},\"id\":{},\"time_base\":\"{}/{}\",\"packets\":{},\"codec\":{}}}",
                    s.index,
                    esc(&kind),
                    s.id,
                    s.time_base.0,
                    s.time_base.1,
                    s.packets.len(),
                    esc(&s.codec)
                )
            })
            .collect();
        let un: Vec<String> = prep
            .facts
            .unindexed
            .iter()
            .map(|(i, r)| format!("{{\"track\":{},\"why\":{}}}", esc(i), esc(r)))
            .collect();
        return Ok((
            format!(
                "{{\"command\":\"scan\",\"container\":{},\"out_format\":{},\"video_packets\":{},\"first_pts\":{},\"end\":{},\"clean_starts\":{},\"streams\":[{}],\"unindexed\":[{}],\"timing_ms\":{{\"load\":{:.1},\"scan\":{:.1}}}}}",
                esc(&prep.scan.container),
                esc(prep.out_format),
                v.packets.len(),
                ms(prep.facts.video.first_pts()),
                ms(prep.facts.video.end_time()),
                prep.facts.video.clean_starts().len(),
                streams.join(","),
                un.join(","),
                t_load.as_secs_f64() * 1e3,
                t_scan.as_secs_f64() * 1e3
            ),
            true,
        ));
    }
    // plan / save
    let src = SourceRef {
        identity: a.input.to_string_lossy().into_owned(),
        size: std::fs::metadata(&a.input).map_or(0, |m| m.len()),
        start: prep.facts.video.first_pts(),
        end: prep.facts.video.end_time(),
    };
    let mut doc = Document::new(src, prep.track_ids());
    doc.set_mode(if a.separate {
        SaveMode::Separate
    } else {
        SaveMode::Joined
    });
    if a.whole {
        doc.add(prep.facts.video.first_pts(), prep.facts.video.end_time())
            .map_err(|e| format!("range refused: {e}"))?;
    }
    for (s, e) in &a.ranges {
        doc.add(Time::from_millis(*s), Time::from_millis(*e))
            .map_err(|e| format!("range refused: {e}"))?;
    }
    for (s, e) in &a.ranges_exact {
        doc.add(*s, *e).map_err(|e| format!("range refused: {e}"))?;
    }
    for t in &a.exclude {
        doc.set_include_in_output(t, false)
            .map_err(|e| e.to_string())?;
    }
    for t in &a.bake {
        doc.set_bake_gain(t, true).map_err(|e| e.to_string())?;
    }
    for t in &a.mute {
        doc.set_preview_muted(t, true).map_err(|e| e.to_string())?;
    }
    for (t, g) in &a.gains {
        doc.set_preview_gain(t, *g).map_err(|e| e.to_string())?;
    }
    if a.cmd == "exact-plan" || a.cmd == "exact-save" {
        return run_exact(a, &ff, &opened, &doc, t_load, t_scan);
    }
    if a.cmd == "export-plan" || a.cmd == "export" || a.cmd == "export-verify" {
        return run_export(a, &ff, &opened, &doc, t_load, t_scan);
    }
    let plan = match plan_fast_save(&doc, &prep.facts, a.policy) {
        Ok(p) => p,
        Err(bl) => {
            let items: Vec<String> = bl.iter().map(|b| esc(&blocker_text(b))).collect();
            return Ok((
                format!(
                    "{{\"command\":\"{}\",\"refused\":true,\"blockers\":[{}]}}",
                    a.cmd,
                    items.join(",")
                ),
                false,
            ));
        }
    };
    let text = plan_text(&plan);
    let lines: Vec<String> = text.lines.iter().map(|l| esc(l)).collect();
    let plan_part = format!(
        "\"plan\":{},\"text\":{{\"title\":{},\"lines\":[{}]}}",
        plan_json(&plan),
        esc(&text.title),
        lines.join(",")
    );
    if a.cmd == "plan" {
        return Ok((format!("{{\"command\":\"plan\",{plan_part}}}"), true));
    }
    // save
    if !plan.exact && !a.accept_inexact {
        return Ok((
            format!(
                "{{\"command\":\"save\",\"refused\":true,\"reason\":\"the cut is not exact; pass --accept-inexact after reading the plan\",{plan_part}}}"
            ),
            false,
        ));
    }
    let out_dir = a.out_dir.clone().ok_or("--out-dir is required for save")?;
    let names: Vec<String> = if a.names.is_empty() {
        (0..plan.files.len())
            .map(|i| {
                default_output_name(
                    &a.input,
                    if a.separate {
                        SaveMode::Separate
                    } else {
                        SaveMode::Joined
                    },
                    i,
                    plan.files.len(),
                )
            })
            .collect()
    } else {
        a.names.clone()
    };
    let cancel = CancelToken::new();
    let registry = open_registry(a)?;
    let owner = editor::jobs::current_owner();
    let t2 = Instant::now();
    let rep = match &iso {
        Some(i) => fast_save_isolated(
            &ff,
            i,
            &opened,
            &plan,
            Path::new(&out_dir),
            &names,
            &cancel,
            registry.as_ref().map(|r| (r, owner)),
            &mut |_| {},
        ),
        None => fast_save(
            &ff,
            &opened,
            &plan,
            Path::new(&out_dir),
            &names,
            &cancel,
            registry.as_ref().map(|r| (r, owner)),
            &mut |_| {},
        ),
    };
    let t_save = t2.elapsed();
    let files: Vec<String> = rep
        .files
        .iter()
        .map(|f| {
            format!(
                "{{\"path\":{},\"bytes\":{},\"packets\":{:?},\"video_duration\":{},\"first_video_pts\":{},\"inexact_timestamps\":{},\"max_rounding_error_ns\":{}}}",
                esc(&f.path.to_string_lossy()),
                f.verify.bytes,
                f.verify.packets,
                ms(f.verify.video_duration),
                ms(f.verify.first_video_pts),
                f.remux.inexact_timestamps,
                f.remux.max_rounding_error_ns
            )
        })
        .collect();
    let meta = rep.metadata.as_ref().map_or("null".to_string(), |m| {
        let per: Vec<String> = m
            .transferred
            .iter()
            .map(|r| {
                format!(
                    "{{\"stream\":{},\"transferred\":[{}],\"omitted\":[{}]}}",
                    r.stream.map_or("null".into(), |s| s.to_string()),
                    r.transferred
                        .iter()
                        .map(|k| esc(k))
                        .collect::<Vec<_>>()
                        .join(","),
                    r.omitted
                        .iter()
                        .map(|k| esc(k))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            })
            .collect();
        format!(
            "{{\"copied_or_omitted\":[{}],\"recomputed\":[{}]}}",
            per.join(","),
            m.recomputed
                .iter()
                .map(|k| esc(k))
                .collect::<Vec<_>>()
                .join(",")
        )
    });
    let err = rep
        .outcome
        .error
        .as_ref()
        .map_or("null".to_string(), |e| esc(&save_error_text(e)));
    let ok = rep.outcome.error.is_none();
    Ok((
        format!(
            "{{\"command\":\"save\",\"ok\":{ok},\"error\":{err},\"files\":[{}],\"metadata\":{meta},{plan_part},\"timing_ms\":{{\"load\":{:.1},\"scan\":{:.1},\"save_and_verify\":{:.1}}}}}",
            files.join(","),
            t_load.as_secs_f64() * 1e3,
            t_scan.as_secs_f64() * 1e3,
            t_save.as_secs_f64() * 1e3
        ),
        ok,
    ))
}

fn run_exact(
    a: &Args,
    ff: &Ffmpeg,
    opened: &editor::save::Opened,
    doc: &Document,
    t_load: std::time::Duration,
    t_scan: std::time::Duration,
) -> Result<(String, bool), String> {
    let prep = &opened.prepared;
    let plan = match plan_exact_save(doc, &prep.facts.video, &prep.track_ids()) {
        Ok(p) => p,
        Err(bl) => {
            let items: Vec<String> = bl.iter().map(|b| esc(&b.to_string())).collect();
            return Ok((
                format!(
                    "{{\"command\":\"{}\",\"refused\":true,\"blockers\":[{}]}}",
                    a.cmd,
                    items.join(",")
                ),
                false,
            ));
        }
    };
    let settings = ExactSettings {
        encoder: a.encoder,
        quality: a.quality,
        ..ExactSettings::default()
    };
    let fmt = match planned_format(prep, &plan, &settings) {
        Ok(f) => f,
        Err(u) => {
            return Ok((
                format!(
                    "{{\"command\":\"{}\",\"refused\":true,\"unsupported\":{}}}",
                    a.cmd,
                    esc(&u.to_string())
                ),
                false,
            ));
        }
    };
    let segs: Vec<String> = plan
        .files
        .iter()
        .map(|f| {
            let ss: Vec<String> = f
                .segments
                .iter()
                .map(|s| {
                    format!(
                        "{{\"range\":{},\"requested_ms\":[{},{}],\"first_frame\":{},\"last_frame\":{},\"frames\":{},\"start_ms\":{},\"end_ms\":{},\"out_start_ms\":{},\"start_delta_ms\":{},\"end_delta_ms\":{}}}",
                        s.range_id.0,
                        ms(s.requested.start()),
                        ms(s.requested.end()),
                        s.first_frame.rank,
                        s.last_frame.rank,
                        s.frames,
                        ms(s.start),
                        ms(s.end),
                        ms(s.out_start),
                        ms(s.start_delta),
                        ms(s.end_delta)
                    )
                })
                .collect();
            format!(
                "{{\"index\":{},\"of\":{},\"duration_ms\":{},\"segments\":[{}]}}",
                f.index,
                f.of,
                ms(f.duration),
                ss.join(",")
            )
        })
        .collect();
    let tracks: Vec<String> = plan
        .tracks
        .iter()
        .map(|t| format!("{{\"id\":{},\"gain\":{}}}", esc(&t.id), t.gain))
        .collect();
    let plan_part = format!(
        "\"plan\":{{\"frame_exact\":{},\"files\":[{}],\"tracks\":[{}]}},\"format\":{{\"container\":{},\"video\":{},\"encoder\":{},\"audio\":{},\"audio_tracks\":{},\"rate_control\":{}}}",
        plan.frame_exact,
        segs.join(","),
        tracks.join(","),
        esc(fmt.container),
        esc(fmt.video_codec),
        esc(fmt.encoder),
        esc(fmt.audio_codec),
        fmt.audio_tracks,
        esc(&fmt.rate_control)
    );
    if a.print_args {
        // diagnostics: the helper command line and filter graph of file 0 (placeholders for the temporary paths)
        let f0 = plan.files.first().ok_or("no file planned")?;
        let g = editor::exact::filter_graph(prep, &plan, f0)?;
        let args = editor::exact::helper_args(
            prep,
            &plan,
            f0,
            &a.input,
            Path::new("<filter-file>"),
            Path::new("<output>"),
            &settings,
        )?;
        let list: Vec<String> = args.iter().map(|x| esc(&x.to_string_lossy())).collect();
        return Ok((
            format!(
                "{{\"command\":\"{}\",\"graph\":{},\"args\":[{}]}}",
                a.cmd,
                esc(&g),
                list.join(",")
            ),
            true,
        ));
    }
    if a.cmd == "exact-plan" {
        return Ok((format!("{{\"command\":\"exact-plan\",{plan_part}}}"), true));
    }
    let out_dir = a
        .out_dir
        .clone()
        .ok_or("--out-dir is required for exact-save")?;
    let mode = if a.separate {
        SaveMode::Separate
    } else {
        SaveMode::Joined
    };
    let names: Vec<String> = if a.names.is_empty() {
        (0..plan.files.len())
            .map(|i| default_output_name(&a.input, mode, i, plan.files.len()))
            .collect()
    } else {
        a.names.clone()
    };
    let tools = HelperTools::verify(&a.ffmpeg_dir)?;
    let cancel = CancelToken::new();
    if let Some(ms_) = a.cancel_after_ms {
        let c = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(ms_));
            c.cancel();
        });
    }
    let registry = open_registry(a)?;
    let owner = editor::jobs::current_owner();
    let t2 = Instant::now();
    let rep = exact_save(
        ff,
        &tools,
        opened,
        &plan,
        Path::new(&out_dir),
        &names,
        &settings,
        &cancel,
        registry.as_ref().map(|r| (r, owner)),
        &mut |_| {},
    )?;
    let t_save = t2.elapsed();
    let files: Vec<String> = rep
        .files
        .iter()
        .map(|f| {
            format!(
                "{{\"path\":{},\"bytes\":{},\"frames\":{},\"video_duration_ms\":{},\"first_video_pts_ms\":{},\"audio_duration_ms\":[{}],\"decode_clean\":{},\"encoder_seconds\":{:.2}}}",
                esc(&f.path.to_string_lossy()),
                f.check.bytes,
                f.check.video_frames,
                ms(f.check.video_duration),
                ms(f.check.first_video_pts),
                f.check.audio_durations.iter().map(|d| ms(*d).to_string()).collect::<Vec<_>>().join(","),
                f.check.decode_clean,
                f.run.seconds
            )
        })
        .collect();
    let err = rep
        .outcome
        .error
        .as_ref()
        .map_or("null".to_string(), |e| esc(&save_error_text(e)));
    let ok = rep.outcome.error.is_none();
    Ok((
        format!(
            "{{\"command\":\"exact-save\",\"ok\":{ok},\"error\":{err},\"files\":[{}],{plan_part},\"timing_ms\":{{\"load\":{:.1},\"scan\":{:.1},\"save_and_verify\":{:.1}}}}}",
            files.join(","),
            t_load.as_secs_f64() * 1e3,
            t_scan.as_secs_f64() * 1e3,
            t_save.as_secs_f64() * 1e3
        ),
        ok,
    ))
}

// ---- Task 015: export-plan / export ---------------------------------------------------------------------------------------------------------------
//   mf-edittool export-plan ... [--whole | --range ...] [--container mp4|mkv] [--codec h264|hevc] [--resolution source|1080|720|480|360]
//                               [--fps source|60|30] [--mode quality|bitrate|size] [--profile high|balanced|compact] [--video-kbps N]
//                               [--limit "25 MB"] [--audio-kbps N] [--audio-kbps-track id=N] [--max-attempts N] [--encoder auto|nvenc|mf]
//   mf-edittool export      ... same ... --out-dir O [--name N]... [--cancel-after-ms T]

fn parse_export(a: &Args) -> Result<ExportRequest, String> {
    use export_core::request::{
        Container, EncoderPreference, FpsChoice, QualityMode, QualityProfile, ResolutionChoice,
        VideoCodec,
    };
    let mut r = ExportRequest::default();
    let get = |k: &str| {
        a.export_opts
            .iter()
            .find(|(kk, _)| kk == k)
            .map(|(_, v)| v.as_str())
    };
    // a preset only FILLS the request (like the buttons of the panel); every other option below still overrides it
    if let Some(v) = get("--preset") {
        r = match v {
            "preferred" => export_core::request::Preset::PreferredQuality,
            "compact" => export_core::request::Preset::CompactFile,
            "1080p60" => export_core::request::Preset::Hd1080p60,
            "1080p30" => export_core::request::Preset::Hd1080p30,
            "720p30" => export_core::request::Preset::Hd720p30,
            o => {
                return Err(format!(
                    "unknown preset '{o}' (preferred|compact|1080p60|1080p30|720p30)"
                ));
            }
        }
        .request();
    }
    if let Some(v) = get("--audio-mode") {
        r.audio_mode = match v {
            "separate" => export_core::request::AudioMode::Separate,
            "mix" => export_core::request::AudioMode::Mix,
            "none" => export_core::request::AudioMode::None,
            o => return Err(format!("unknown audio mode '{o}' (separate|mix|none)")),
        };
    }
    if let Some(v) = get("--container") {
        r.container = match v {
            "mp4" => Container::Mp4,
            "mkv" => Container::Matroska,
            "webm" => Container::WebM,
            o => return Err(format!("unknown container '{o}' (mp4|mkv|webm)")),
        };
    }
    if let Some(v) = get("--codec") {
        r.video_codec = match v {
            "h264" => VideoCodec::H264,
            "hevc" => VideoCodec::Hevc,
            "av1" => VideoCodec::Av1,
            o => return Err(format!("unknown codec '{o}' (h264|hevc|av1)")),
        };
    }
    if let Some(v) = get("--encoder") {
        r.encoder = match v {
            "auto" => EncoderPreference::Auto,
            "nvenc" => EncoderPreference::Nvenc,
            "mf" => EncoderPreference::MediaFoundation,
            o => return Err(format!("unknown encoder '{o}' (auto|nvenc|mf)")),
        };
    }
    if let Some(v) = get("--resolution") {
        r.resolution = match v {
            "source" => ResolutionChoice::Source,
            h => ResolutionChoice::MaxHeight(h.parse().map_err(|_| "bad --resolution")?),
        };
    }
    if let Some(v) = get("--fps") {
        r.fps = match v {
            "source" => FpsChoice::Source,
            n => FpsChoice::AtMost(n.parse().map_err(|_| "bad --fps")?),
        };
    }
    let profile = match get("--profile").unwrap_or("balanced") {
        "high" => QualityProfile::High,
        "balanced" => QualityProfile::Balanced,
        "compact" => QualityProfile::Compact,
        o => return Err(format!("unknown profile '{o}'")),
    };
    let explicit_quality =
        get("--mode").is_some() || get("--profile").is_some() || get("--preset").is_none();
    let quality = match get("--mode").unwrap_or("quality") {
        "quality" => QualityMode::Preferred(profile),
        "bitrate" => QualityMode::TargetBitrate {
            video_kbps: get("--video-kbps")
                .ok_or("--video-kbps is required for --mode bitrate")?
                .parse()
                .map_err(|_| "bad --video-kbps")?,
        },
        "size" => QualityMode::MaxSize(
            export_core::units::ByteLimit::parse(
                get("--limit").ok_or("--limit is required for --mode size")?,
            )
            .map_err(|e| e.to_string())?,
        ),
        o => return Err(format!("unknown mode '{o}' (quality|bitrate|size)")),
    };
    if explicit_quality {
        r.quality = quality;
    }
    if let Some(v) = get("--audio-kbps") {
        r.audio_kbps = v.parse().map_err(|_| "bad --audio-kbps")?;
    }
    for (k, v) in &a.export_opts {
        if k == "--audio-kbps-track" {
            let (t, n) = v
                .split_once('=')
                .ok_or("--audio-kbps-track needs id=kbps")?;
            r.audio_overrides
                .push((t.to_string(), n.parse().map_err(|_| "bad kbps")?));
        }
    }
    if let Some(v) = get("--max-attempts") {
        r.max_attempts = v.parse().map_err(|_| "bad --max-attempts")?;
    }
    Ok(r)
}

fn run_export(
    a: &Args,
    ff: &Ffmpeg,
    opened: &editor::save::Opened,
    doc: &Document,
    t_load: std::time::Duration,
    t_scan: std::time::Duration,
) -> Result<(String, bool), String> {
    let prep = &opened.prepared;
    let plan = match plan_exact_save(doc, &prep.facts.video, &prep.track_ids()) {
        Ok(p) => p,
        Err(bl) => {
            let items: Vec<String> = bl.iter().map(|b| esc(&b.to_string())).collect();
            return Ok((
                format!(
                    "{{\"command\":\"{}\",\"refused\":true,\"blockers\":[{}]}}",
                    a.cmd,
                    items.join(",")
                ),
                false,
            ));
        }
    };
    let req = parse_export(a)?;
    let tools = HelperTools::verify(&a.ffmpeg_dir)?;
    let never = || false;
    let streams = editor::export::probe_streams(&tools, &a.input, &never)?;
    let source = editor::export::source_for_export(prep, &streams)?;
    let files: Vec<FileInput> = editor::export::file_inputs(&plan);
    let tracks: Vec<TrackInput> = plan
        .tracks
        .iter()
        .map(|t| TrackInput {
            id: t.id.clone(),
            sample_rate: source
                .audio
                .iter()
                .find(|s| s.id == t.id)
                .map_or(48_000, |s| s.sample_rate),
            gain: t.gain,
        })
        .collect();
    // the table as it holds on THIS computer (Task 016): withdrawn entries for encoders that are missing or do not start here
    let env = editor::export::probe_environment(&tools);
    let resolved = export_core::caps::Capabilities::builtin().resolve(&env);
    // `--experimental-capabilities` is for the scenario that verifies a capability; the result is labelled as an experiment in the JSON
    let caps = if a.experimental {
        resolved.into_experimental()
    } else {
        resolved
    };
    let ex = match export_core::plan::build(
        &req,
        &source,
        &caps,
        &files,
        &tracks,
        export_core::budget::OverheadModel::PROPOSAL,
    ) {
        Ok(p) => p,
        Err(e) => {
            return Ok((
                format!(
                    "{{\"command\":\"{}\",\"refused\":true,\"reason\":{}}}",
                    a.cmd,
                    esc(&e.to_string())
                ),
                false,
            ));
        }
    };
    let rows: Vec<String> = ex
        .summary_rows(source.video.fps)
        .iter()
        .map(|(k, v)| format!("{{\"label\":{},\"value\":{}}}", esc(k), esc(v)))
        .collect();
    let per_file: Vec<String> = ex
        .files
        .iter()
        .map(|f| {
            let b = f.budget.map_or("null".to_string(), |b| {
                format!(
                    "{{\"limit_bytes\":{},\"audio_bytes\":{},\"container_bytes\":{},\"reserve_bytes\":{},\"video_bytes\":{},\"video_kbps\":{},\"total_kbps\":{}}}",
                    b.limit_bytes, b.audio_bytes, b.container_bytes, b.reserve_bytes, b.video_bytes, b.video_kbps, b.total_kbps
                )
            });
            format!(
                "{{\"index\":{},\"duration_us\":{},\"video_frames\":{},\"expected_bytes\":{},\"upper_bound_bytes\":{},\"guaranteed_max_bytes\":{},\"budget\":{b}}}",
                f.index,
                f.duration_us,
                f.video_frames,
                f.size.expected_bytes.map_or("null".to_string(), |x| x.to_string()),
                f.size.upper_bound_bytes,
                f.size.guaranteed_max_bytes.map_or("null".to_string(), |x| x.to_string())
            )
        })
        .collect();
    // what the exact plan decided per segment (exact fractions): frames, first/last frame, the picture span and the requested range
    let seg_rows: Vec<String> = plan
        .files
        .iter()
        .flat_map(|f| {
            f.segments.iter().map(move |s| {
                format!(
                    "{{\"file\":{},\"frames\":{},\"first_rank\":{},\"first_pts\":{},\"last_rank\":{},\"last_pts\":{},\"requested\":[{},{}],\"span\":[{},{}],\"out_start\":{}}}",
                    f.index,
                    s.frames,
                    s.first_frame.rank,
                    s.first_frame.pts,
                    s.last_frame.rank,
                    s.last_frame.pts,
                    ms(s.requested.start()),
                    ms(s.requested.end()),
                    ms(s.start),
                    ms(s.end),
                    ms(s.out_start)
                )
            })
        })
        .collect();
    let segment_frames: usize = plan
        .files
        .iter()
        .flat_map(|f| f.segments.iter())
        .map(|s| s.frames)
        .sum();
    let plan_part = format!(
        "\"segment_frames_total\":{segment_frames},\"segments\":[{}],\"summary\":[{}],\"plan_files\":[{}],\"geometry\":{{\"width\":{},\"height\":{},\"scaled\":{}}},\"encoder\":{},\"experimental\":{}",
        seg_rows.join(","),
        rows.join(","),
        per_file.join(","),
        ex.geometry.width,
        ex.geometry.height,
        ex.geometry.scaled,
        esc(ex.encoder.id.ffmpeg_name()),
        a.experimental
    );
    if a.cmd == "export-plan" {
        return Ok((format!("{{\"command\":\"export-plan\",{plan_part}}}"), true));
    }
    if a.cmd == "export-verify" {
        // the production check (decoded pictures, streams, durations, size) applied to an EXISTING file, against the plan of this request; nothing is written
        let file = a.verify_file.as_ref().ok_or("--verify-file is required")?;
        let cancel = CancelToken::new();
        if let Some(ms_) = a.cancel_after_ms {
            let c = cancel.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(ms_));
                c.cancel();
            });
        }
        let t3 = Instant::now();
        let res = editor::export::verify_export_output(
            ff,
            &tools,
            file,
            prep,
            &plan,
            &plan.files[0],
            &ex,
            &|| cancel.is_cancelled(),
            &mut |_| {},
        );
        let secs = t3.elapsed().as_secs_f64();
        let (ok, err, c) = match &res {
            Ok(c) => (
                true,
                "null".to_string(),
                format!(
                    "{{\"bytes\":{},\"frames\":{},\"video_duration_ms\":{}}}",
                    c.bytes,
                    c.video_frames,
                    ms(c.video_duration)
                ),
            ),
            Err(e) => (false, esc(e), "null".to_string()),
        };
        return Ok((
            format!(
                "{{\"command\":\"export-verify\",\"ok\":{ok},\"error\":{err},\"check\":{c},\"planned_frames\":{},\"verify_seconds\":{secs:.2}}}",
                ex.files[0].video_frames
            ),
            ok,
        ));
    }
    let out_dir = a
        .out_dir
        .clone()
        .ok_or("--out-dir is required for export")?;
    let mode = if a.separate {
        SaveMode::Separate
    } else {
        SaveMode::Joined
    };
    let names: Vec<String> = if a.names.is_empty() {
        (0..plan.files.len())
            .map(|i| {
                let n = default_output_name(&a.input, mode, i, plan.files.len());
                // the container decides the extension of an export
                Path::new(&n)
                    .with_extension(req.container.extension())
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    } else {
        a.names.clone()
    };
    let cancel = CancelToken::new();
    if let Some(ms_) = a.cancel_after_ms {
        let c = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(ms_));
            c.cancel();
        });
    }
    let registry = open_registry(a)?;
    let owner = editor::jobs::current_owner();
    let t2 = Instant::now();
    let rep = editor::export::export_save(
        ff,
        &tools,
        opened,
        &plan,
        &ex,
        Path::new(&out_dir),
        &names,
        None,
        &cancel,
        registry.as_ref().map(|r| (r, owner)),
        &mut |st| {
            if a.cancel_at_validation
                && matches!(st, editor::export::ExportStatus::Validating { .. })
            {
                cancel.cancel();
            }
        },
        &mut |_| {},
    )?;
    let t_save = t2.elapsed();
    let files_json: Vec<String> = rep
        .files
        .iter()
        .map(|(p, c)| {
            format!(
                "{{\"path\":{},\"bytes\":{},\"frames\":{},\"video_duration_ms\":{},\"audio_duration_ms\":[{}],\"width\":{},\"height\":{},\"video_payload\":{},\"audio_payload\":{},\"container_overhead\":{}}}",
                esc(&p.to_string_lossy()),
                c.bytes,
                c.video_frames,
                ms(c.video_duration),
                c.audio_durations.iter().map(|d| ms(*d).to_string()).collect::<Vec<_>>().join(","),
                c.size.0,
                c.size.1,
                c.video_payload,
                c.audio_payload,
                c.container_overhead
            )
        })
        .collect();
    let attempts: Vec<String> = rep
        .attempts
        .iter()
        .map(|t| {
            format!(
                "{{\"file\":{},\"attempt\":{},\"video_kbps\":{},\"bytes\":{},\"video_payload\":{},\"audio_payload\":{},\"container_overhead\":{},\"seconds\":{:.2}}}",
                t.file,
                t.attempt,
                t.video_kbps.map_or("null".to_string(), |k| k.to_string()),
                t.bytes,
                t.video_payload,
                t.audio_payload,
                t.container_overhead,
                t.seconds
            )
        })
        .collect();
    let gave_up = rep.gave_up.as_ref().map_or("null".to_string(), |(i, g)| {
        format!("{{\"file\":{i},\"reason\":{}}}", esc(&g.explain()))
    });
    let err = rep
        .outcome
        .error
        .as_ref()
        .map_or("null".to_string(), |e| esc(&save_error_text(e)));
    let ok = rep.outcome.error.is_none();
    Ok((
        format!(
            "{{\"command\":\"export\",\"ok\":{ok},\"error\":{err},\"gave_up\":{gave_up},\"files\":[{}],\"attempts\":[{}],{plan_part},\"timing_ms\":{{\"load\":{:.1},\"scan\":{:.1},\"export\":{:.1}}}}}",
            files_json.join(","),
            attempts.join(","),
            t_load.as_secs_f64() * 1e3,
            t_scan.as_secs_f64() * 1e3,
            t_save.as_secs_f64() * 1e3
        ),
        ok,
    ))
}

/// `caps`: what the verified FFmpeg set and this computer offer, and the capability table that follows (EXP-CAP-01). Needs only `--ffmpeg-dir`.
fn run_caps(a: &Args) -> Result<(String, bool), String> {
    use export_core::caps::{Capabilities, Verification};
    use export_core::request::{AudioCodec, Container, VideoCodec};
    let tools = HelperTools::verify(&a.ffmpeg_dir)?;
    let t = Instant::now();
    let env = editor::export::probe_environment(&tools);
    let secs = t.elapsed().as_secs_f64();
    let caps = Capabilities::builtin().resolve(&env);
    let v = |x: Verification| match x {
        Verification::Verified(e) => format!("{{\"state\":\"verified\",\"evidence\":{}}}", esc(e)),
        Verification::NotVerified => "{\"state\":\"not_verified\"}".to_string(),
        Verification::Unsupported(w) => format!("{{\"state\":\"unsupported\",\"why\":{}}}", esc(w)),
    };
    let quote = |l: &[String]| l.iter().map(|s| esc(s)).collect::<Vec<_>>().join(",");
    let encs: Vec<String> = caps
        .encoders
        .iter()
        .map(|e| {
            format!(
                "{{\"encoder\":{},\"codec\":{},\"quality\":{},\"bitrate\":{},\"max_size\":{},\"hardware\":{}}}",
                esc(e.id.ffmpeg_name()),
                esc(e.codec.label()),
                v(e.quality),
                v(e.bitrate),
                v(e.max_size),
                v(e.hardware)
            )
        })
        .collect();
    let mut pairs = Vec::new();
    for c in [Container::Mp4, Container::Matroska, Container::WebM] {
        for vc in [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1] {
            for ac in [AudioCodec::Aac, AudioCodec::Opus] {
                pairs.push(format!(
                    "{{\"container\":{},\"video\":{},\"audio\":{},\"verdict\":{}}}",
                    esc(c.label()),
                    esc(vc.label()),
                    esc(&format!("{ac:?}")),
                    v(caps.container_allows(c, vc, ac))
                ));
            }
        }
    }
    Ok((
        format!(
            "{{\"command\":\"caps\",\"ffmpeg_version\":{},\"evidence_build_ok\":{},\"encoders_present_known\":[{}],\"encoders_working\":[{}],\"probe_seconds\":{:.2},\"encoders\":[{}],\"container_pairs\":[{}]}}",
            esc(&env.ffmpeg_version),
            caps.evidence_build_ok,
            quote(
                &env.encoders_present
                    .iter()
                    .filter(|n| ["h264_nvenc", "hevc_nvenc", "h264_mf"].contains(&n.as_str()))
                    .cloned()
                    .collect::<Vec<_>>()
            ),
            quote(&env.encoders_working),
            secs,
            encs.join(","),
            pairs.join(",")
        ),
        true,
    ))
}

/// `thumbs`: the timeline thumbnail service of the editor, driven without a window (Task 017-T, EDT-THUMB-01/02). `--scenario map|zoom|cancel|hold|close`.
fn run_thumbs(a: &Args) -> Result<(String, bool), String> {
    use editor::timeline_thumbs::{
        CACHE_BUDGET_BYTES, TILE_BYTES, TILE_H, TILE_W, TileCache, TileKey, TimelineThumbs,
        step_ms_for, visible_indices,
    };
    use std::sync::atomic::Ordering;
    use std::time::Duration;
    let get = |k: &str| {
        a.export_opts
            .iter()
            .find(|(kk, _)| kk == k)
            .map(|(_, v)| v.as_str())
    };
    let num = |k: &str, d: f64| get(k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(d);
    let scenario = get("--scenario").unwrap_or("map");
    let (width, clip_end) = (num("--width-px", 1200.0), num("--clip-end", 60.0));
    let work = a
        .out_dir
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("mf-thumbs-harness"));
    let start = |dir: &Path| {
        TimelineThumbs::start(a.ffmpeg_dir.clone(), a.input.clone(), dir.to_path_buf())
    };
    let wait_for = |svc: &TimelineThumbs,
                    want: &[TileKey],
                    cache: &mut TileCache,
                    evicted: &mut usize,
                    limit: Duration|
     -> bool {
        let t = Instant::now();
        loop {
            for (k, rgb) in svc.take_done() {
                *evicted += cache.insert(k, rgb).len();
            }
            if want.iter().all(|k| cache.contains(k) || svc.is_failed(k)) {
                return true;
            }
            if t.elapsed() > limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    };
    let stats_json = |svc: &TimelineThumbs| {
        let s = svc.stats();
        format!(
            "{{\"jobs_started\":{},\"jobs_cancelled\":{},\"jobs_failed\":{},\"tiles_done\":{},\"helper_ms\":{},\"last_error\":{}}}",
            s.jobs_started.load(Ordering::Relaxed),
            s.jobs_cancelled.load(Ordering::Relaxed),
            s.jobs_failed.load(Ordering::Relaxed),
            s.tiles_done.load(Ordering::Relaxed),
            s.helper_ms.load(Ordering::Relaxed),
            s.last_error
                .lock()
                .ok()
                .and_then(|l| l.clone())
                .map_or("null".to_string(), |e| esc(&e))
        )
    };
    let keys = |step: u32, idx: &[i64]| -> Vec<TileKey> {
        idx.iter()
            .map(|i| TileKey {
                step_ms: step,
                index: *i,
            })
            .collect()
    };
    let t0 = Instant::now();
    let mut cache = TileCache::new(CACHE_BUDGET_BYTES);
    let mut evicted = 0usize;
    match scenario {
        "map" => {
            let (vs, vspan) = (num("--view-start", 0.0), num("--view-span", 60.0));
            let step = step_ms_for(width / vspan, 86.0);
            let idx = visible_indices(vs, vspan, step, 0.0, clip_end);
            let svc = start(&work)?;
            svc.want(step, &idx);
            let want = keys(step, &idx);
            let ok = wait_for(
                &svc,
                &want,
                &mut cache,
                &mut evicted,
                Duration::from_secs(90),
            );
            let mut tiles = Vec::new();
            for k in &want {
                if let Some(rgb) = cache.get(k) {
                    let n = (TILE_W * TILE_H) as f64;
                    let mut m = [0f64; 3];
                    for px in rgb.as_chunks::<3>().0 {
                        for (c, v) in m.iter_mut().zip(px) {
                            *c += f64::from(*v);
                        }
                    }
                    tiles.push(format!(
                        "{{\"index\":{},\"time_s\":{:.3},\"r\":{:.1},\"g\":{:.1},\"b\":{:.1}}}",
                        k.index,
                        k.time_s(),
                        m[0] / n,
                        m[1] / n,
                        m[2] / n
                    ));
                }
            }
            Ok((
                format!(
                    "{{\"command\":\"thumbs\",\"scenario\":\"map\",\"ok\":{ok},\"step_ms\":{step},\"wanted\":{},\"tiles\":[{}],\"stats\":{},\"elapsed_ms\":{}}}",
                    want.len(),
                    tiles.join(","),
                    stats_json(&svc),
                    t0.elapsed().as_millis()
                ),
                ok,
            ))
        }
        "zoom" => {
            // a fast sequence of zoom levels and scrolls over one clip, with a deliberately small cache (evictions must happen and the budget must hold)
            let budget = (num("--cache-bytes", 24.0 * TILE_BYTES as f64)) as usize;
            cache = TileCache::new(budget);
            let svc = start(&work)?;
            let views = [
                (0.0, 300.0),
                (0.0, 120.0),
                (60.0, 60.0),
                (100.0, 20.0),
                (100.0, 5.0),
                (102.0, 1.5),
                (100.0, 60.0),
                (0.0, 300.0),
                (200.0, 100.0),
                (30.0, 10.0),
            ];
            let mut rows = Vec::new();
            let (mut max_bytes, mut all_ok) = (0usize, true);
            for (vs, vspan) in views {
                let step = step_ms_for(width / vspan, 86.0);
                let idx = visible_indices(vs, vspan, step, 0.0, clip_end);
                // only the tiles that fit the cache are waited for (a view with more tiles than the budget is shown as far as it fits)
                let take = idx.len().min(budget / TILE_BYTES.max(1));
                let shown = &idx[..take];
                let missing: Vec<i64> = shown
                    .iter()
                    .copied()
                    .filter(|i| {
                        !cache.contains(&TileKey {
                            step_ms: step,
                            index: *i,
                        })
                    })
                    .collect();
                // the tiles of the view that are already cached count as used now (the view on screen is what the LRU must keep)
                for i in shown {
                    let _ = cache.get(&TileKey {
                        step_ms: step,
                        index: *i,
                    });
                }
                let t = Instant::now();
                svc.want(step, &missing);
                let want = keys(step, shown);
                let ok = wait_for(
                    &svc,
                    &want,
                    &mut cache,
                    &mut evicted,
                    Duration::from_secs(60),
                );
                all_ok &= ok;
                max_bytes = max_bytes.max(cache.bytes());
                rows.push(format!(
                    "{{\"view\":[{vs},{vspan}],\"step_ms\":{step},\"tiles\":{},\"missing\":{},\"complete\":{ok},\"ms\":{}}}",
                    idx.len(),
                    missing.len(),
                    t.elapsed().as_millis()
                ));
            }
            let within = max_bytes <= budget;
            Ok((
                format!(
                    "{{\"command\":\"thumbs\",\"scenario\":\"zoom\",\"ok\":{},\"budget_bytes\":{budget},\"max_cache_bytes\":{max_bytes},\"within_budget\":{within},\"evicted\":{evicted},\"views\":[{}],\"stats\":{},\"elapsed_ms\":{}}}",
                    all_ok && within,
                    rows.join(","),
                    stats_json(&svc),
                    t0.elapsed().as_millis()
                ),
                all_ok && within,
            ))
        }
        "cancel" => {
            let svc = start(&work)?;
            let far: Vec<i64> = (200..216).collect();
            let near: Vec<i64> = (2..10).collect();
            svc.want(1000, &far);
            std::thread::sleep(Duration::from_millis(num("--delay-ms", 150.0) as u64));
            let t = Instant::now();
            svc.want(1000, &near);
            let want = keys(1000, &near);
            let ok = wait_for(
                &svc,
                &want,
                &mut cache,
                &mut evicted,
                Duration::from_secs(60),
            );
            let far_done = cache.len().saturating_sub(near.len());
            Ok((
                format!(
                    "{{\"command\":\"thumbs\",\"scenario\":\"cancel\",\"ok\":{ok},\"new_range_ms\":{},\"far_tiles_delivered\":{far_done},\"stats\":{},\"elapsed_ms\":{}}}",
                    t.elapsed().as_millis(),
                    stats_json(&svc),
                    t0.elapsed().as_millis()
                ),
                ok,
            ))
        }
        "hold" => {
            let svc = start(&work)?;
            svc.set_hold(true);
            let idx: Vec<i64> = (0..8).collect();
            svc.want(1000, &idx);
            std::thread::sleep(Duration::from_millis(1500));
            let started_during_hold = svc.stats().jobs_started.load(Ordering::Relaxed);
            let tiles_during_hold = svc.stats().tiles_done.load(Ordering::Relaxed);
            svc.set_hold(false);
            let t = Instant::now();
            let want = keys(1000, &idx);
            let ok = wait_for(
                &svc,
                &want,
                &mut cache,
                &mut evicted,
                Duration::from_secs(60),
            );
            let held_ok = started_during_hold == 0 && tiles_during_hold == 0;
            Ok((
                format!(
                    "{{\"command\":\"thumbs\",\"scenario\":\"hold\",\"ok\":{},\"jobs_started_during_hold\":{started_during_hold},\"tiles_during_hold\":{tiles_during_hold},\"after_release_ms\":{},\"stats\":{},\"elapsed_ms\":{}}}",
                    ok && held_ok,
                    t.elapsed().as_millis(),
                    stats_json(&svc),
                    t0.elapsed().as_millis()
                ),
                ok && held_ok,
            ))
        }
        "close" => {
            let svc = start(&work)?;
            let idx: Vec<i64> = (0..16).collect();
            svc.want(1000, &idx);
            std::thread::sleep(Duration::from_millis(num("--delay-ms", 200.0) as u64));
            let s = stats_json(&svc);
            let t = Instant::now();
            drop(svc);
            let drop_ms = t.elapsed().as_millis();
            let left = std::fs::read_dir(&work).map_or(0, |d| d.count());
            Ok((
                format!(
                    "{{\"command\":\"thumbs\",\"scenario\":\"close\",\"ok\":{},\"drop_ms\":{drop_ms},\"files_left_in_work_dir\":{left},\"stats_before_drop\":{s}}}",
                    left == 0
                ),
                left == 0,
            ))
        }
        o => Err(format!(
            "unknown --scenario {o} (map|zoom|cancel|hold|close)"
        )),
    }
}

/// `waves`: the per-track waveform service of the editor driven without a window (Task 017-T, EDT-WAVE-01/02). `--scenario map|hold|close`.
fn run_waves(a: &Args) -> Result<(String, bool), String> {
    use editor::timeline_wave::{Column, TimelineWaves};
    use std::sync::atomic::Ordering;
    use std::time::Duration;
    let get = |k: &str| {
        a.export_opts
            .iter()
            .find(|(kk, _)| kk == k)
            .map(|(_, v)| v.as_str())
    };
    let scenario = get("--scenario").unwrap_or("map");
    let dur: f64 = get("--clip-end")
        .and_then(|v| v.parse().ok())
        .unwrap_or(60.0);
    let streams: Vec<i32> = get("--streams")
        .unwrap_or("1")
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let work = a
        .out_dir
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("mf-waves-harness"));
    let t0 = Instant::now();
    let svc = TimelineWaves::start(
        a.ffmpeg_dir.clone(),
        a.input.clone(),
        work.clone(),
        streams.clone(),
        dur,
    )?;
    let stats = |svc: &TimelineWaves| {
        let s = svc.stats();
        format!(
            "{{\"chunks_done\":{},\"jobs_started\":{},\"jobs_cancelled\":{},\"jobs_failed\":{},\"helper_ms\":{},\"memory_bytes\":{},\"bucket_ms\":{},\"last_error\":{}}}",
            s.chunks_done.load(Ordering::Relaxed),
            s.jobs_started.load(Ordering::Relaxed),
            s.jobs_cancelled.load(Ordering::Relaxed),
            s.jobs_failed.load(Ordering::Relaxed),
            s.helper_ms.load(Ordering::Relaxed),
            svc.memory_bytes(),
            svc.bucket_ms(),
            s.last_error
                .lock()
                .ok()
                .and_then(|l| l.clone())
                .map_or("null".to_string(), |e| esc(&e))
        )
    };
    let wait_all = |svc: &TimelineWaves, limit: Duration| -> bool {
        let t = Instant::now();
        while svc.busy() {
            if t.elapsed() > limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    };
    match scenario {
        "map" => {
            let first_ms = {
                // time of the first visible result (gradual fill)
                let t = Instant::now();
                while svc.progress().0 == 0 && t.elapsed() < Duration::from_secs(60) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                t.elapsed().as_millis()
            };
            let ok = wait_all(&svc, Duration::from_secs(300));
            let px = (dur * 1000.0 / f64::from(svc.bucket_ms())) as usize;
            let mut tracks = Vec::new();
            for k in 0..svc.tracks() {
                let cols = svc.columns(k, 0.0, dur, px);
                let peak = |c: &Column| match c {
                    Column::Range(lo, hi) => i32::from(*hi).max(-i32::from(*lo)),
                    Column::Pending => -1,
                };
                let per_s = (px as f64 / dur).max(1.0) as usize;
                let secs: Vec<String> = cols
                    .chunks(per_s)
                    .map(|c| c.iter().map(peak).max().unwrap_or(-1).to_string())
                    .collect();
                let loud: Vec<usize> = cols
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| peak(c) >= 4)
                    .map(|(i, _)| i)
                    .collect();
                let b = f64::from(svc.bucket_ms());
                // runs of at least 200 ms below the noise floor (peak < 2 of 127): the visible silences
                let mut runs: Vec<String> = Vec::new();
                let (mut run_start, min_run) = (None::<usize>, (200.0 / b) as usize);
                for (i, c) in cols
                    .iter()
                    .chain(std::iter::once(&Column::Range(127, 127)))
                    .enumerate()
                {
                    let quiet = matches!(c, Column::Range(..)) && peak(c) < 2;
                    match (quiet, run_start) {
                        (true, None) => run_start = Some(i),
                        (false, Some(s)) => {
                            if i - s >= min_run && runs.len() < 64 {
                                runs.push(format!("[{},{}]", s as f64 * b, i as f64 * b));
                            }
                            run_start = None;
                        }
                        _ => {}
                    }
                }
                tracks.push(format!(
                    "{{\"track\":{k},\"pending\":{},\"onset_ms\":{},\"last_loud_ms\":{},\"silent_runs\":[{}],\"peak_per_second\":[{}]}}",
                    cols.iter().filter(|c| **c == Column::Pending).count(),
                    loud.first().map_or(-1.0, |i| *i as f64 * b),
                    loud.last().map_or(-1.0, |i| (*i + 1) as f64 * b),
                    runs.join(","),
                    secs.join(",")
                ));
            }
            Ok((
                format!(
                    "{{\"command\":\"waves\",\"scenario\":\"map\",\"ok\":{ok},\"first_visible_ms\":{first_ms},\"progress\":[{},{}],\"tracks\":[{}],\"stats\":{},\"elapsed_ms\":{}}}",
                    svc.progress().0,
                    svc.progress().1,
                    tracks.join(","),
                    stats(&svc),
                    t0.elapsed().as_millis()
                ),
                ok && svc.stats().jobs_failed.load(Ordering::Relaxed) == 0,
            ))
        }
        "hold" => {
            svc.set_hold(true);
            std::thread::sleep(Duration::from_millis(1500));
            let during = svc.stats().jobs_started.load(Ordering::Relaxed);
            let done_during = svc.stats().chunks_done.load(Ordering::Relaxed);
            svc.set_hold(false);
            let t = Instant::now();
            let ok = wait_all(&svc, Duration::from_secs(300));
            let held = during == 0 && done_during == 0;
            Ok((
                format!(
                    "{{\"command\":\"waves\",\"scenario\":\"hold\",\"ok\":{},\"jobs_started_during_hold\":{during},\"chunks_during_hold\":{done_during},\"after_release_ms\":{},\"stats\":{}}}",
                    ok && held,
                    t.elapsed().as_millis(),
                    stats(&svc)
                ),
                ok && held,
            ))
        }
        "close" => {
            std::thread::sleep(Duration::from_millis(
                get("--delay-ms")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(150),
            ));
            let s = stats(&svc);
            let t = Instant::now();
            drop(svc);
            let drop_ms = t.elapsed().as_millis();
            let left = std::fs::read_dir(&work).map_or(0, |d| d.count());
            Ok((
                format!(
                    "{{\"command\":\"waves\",\"scenario\":\"close\",\"ok\":{},\"drop_ms\":{drop_ms},\"files_left_in_work_dir\":{left},\"stats_before_drop\":{s}}}",
                    left == 0
                ),
                left == 0,
            ))
        }
        o => Err(format!("unknown --scenario {o} (map|hold|close)")),
    }
}

fn main() {
    let a = match parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("mf-edittool: {e}");
            std::process::exit(2);
        }
    };
    match run(&a) {
        Ok((json, ok)) => {
            println!("{json}");
            std::process::exit(i32::from(!ok));
        }
        Err(e) => {
            println!("{{\"command\":{},\"error\":{}}}", esc(&a.cmd), esc(&e));
            std::process::exit(1);
        }
    }
}
