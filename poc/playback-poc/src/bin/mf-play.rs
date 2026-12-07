//! `mf-play` — command line of the playback PoC (Task 007, P01-G). EXPERIMENTAL.
//!
//! Commands (all print one JSON object; exit 0 = command completed, 2 = could not run, 64 = usage; verdicts are judged by scripts/run-p01g.ps1):
//!   inventory
//!   info <file>
//!   play <file> [--secs N] [--tracks K] [--paced 0|1] [--ids 0|1] [--start S] [--luid L] [--sw 1] [--audio-realtime 0|1]
//!   seek-bench <file> [--n N] [--mode accurate|key] [--seed S] [--burst K] [--luid L]
//!   first-frame <file> [--n N] [--luid L]
//!   resume-bench <file> [--n N] [--luid L]
//!   switch <fileA> <fileB> [--n N] [--luid L]
//!   cycle <file> [--n N] [--audio K] [--new-gpu 0|1] [--luid L]
//!   mix <file> --tracks N [--scenario basic|controls|seek] [--realtime 0|1] [--secs S] [--luid L]
//!   bad <dir>
//! No window, no audio device, no microphone: video is converted to an off-screen target, audio is mixed into a silent sink.

#![deny(unsafe_code)]

use std::path::Path;
use std::time::{Duration, Instant};

use capture_poc::stream_stats::Hist;
use mf_harness::json::Json;
use playback_poc::clock::HNS_PER_S;
use playback_poc::container;
use playback_poc::media::{AudioSource, Gpu, VideoSource, inspect, list_video_decoders};
use playback_poc::mixer::{RATE, goertzel_amplitude};
use playback_poc::player::{AudioSet, Event, MixEvent, MixerCfg, VideoPlayer, new_clock};
use playback_poc::sysinfo;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn num(args: &[String], name: &str, d: f64) -> f64 {
    arg(args, name).and_then(|v| v.parse().ok()).unwrap_or(d)
}

fn fail(msg: &str) -> ! {
    eprintln!("mf-play: {msg}");
    std::process::exit(2);
}

fn emit(j: &Json) {
    println!("{}", j.pretty());
}

fn gpu(args: &[String]) -> Gpu {
    Gpu::new(arg(args, "--luid").as_deref()).unwrap_or_else(|e| fail(&format!("GPU: {e}")))
}

/// Audio order rule: `--order reverse` / `natural` are explicit; `--order auto` binds the container audio tracks to the backend streams by
/// `container::bind_audio` (properties first, the measured per-container rule only when the properties cannot tell) and refuses an unverified mapping.
fn reverse(path: &str, args: &[String]) -> bool {
    match arg(args, "--order").as_deref() {
        Some("reverse") => true,
        Some("auto") => {
            let info = container::read_container(Path::new(path))
                .unwrap_or_else(|e| fail(&format!("container: {e}")));
            let backend: Vec<(u32, u32)> = inspect(path)
                .unwrap_or_else(|e| fail(&e))
                .streams
                .iter()
                .filter(|s| s.kind == playback_poc::media::Kind::Audio)
                .map(|s| s.audio)
                .collect();
            let b = container::bind_audio(&info, &backend);
            if let container::BindingBasis::Unverified(r) = &b.basis {
                fail(&format!("audio track mapping unverified: {r}"));
            }
            backend.len() > 1 && b.backend_ordinal.first() == Some(&(backend.len() - 1))
        }
        _ => false,
    }
}

/// Dominant test tone (300 + 200 k Hz, k = 0..7) of every audio stream: documents which Source Reader stream carries which file track.
fn tones(path: &str) -> Json {
    let n = inspect(path).map_or(0, |f| {
        f.streams
            .iter()
            .filter(|s| s.kind == playback_poc::media::Kind::Audio)
            .count()
    });
    let mut rows = Vec::new();
    for ord in 0..n {
        let mut dom = Json::Null;
        if let Ok(mut a) = AudioSource::open(path, ord, false) {
            let mut buf: Vec<f32> = Vec::new();
            while buf.len() < 48_000 * 2 / 2 {
                match a.read_next() {
                    Ok(Some(b)) => buf.extend(b.data),
                    _ => break,
                }
            }
            let amps: Vec<f32> = (0..8)
                .map(|k| goertzel_amplitude(&buf, 300.0 + 200.0 * k as f32, RATE as f32))
                .collect();
            let best = amps
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(k, v)| (k, *v));
            if let Some((k, v)) = best {
                dom = Json::obj([
                    ("tone_index", Json::UInt(k as u64)),
                    ("tone_hz", Json::UInt(300 + 200 * k as u64)),
                    ("amplitude", Json::Num(f64::from(v))),
                ]);
            }
        }
        rows.push(Json::obj([
            ("source_reader_audio_ordinal", Json::UInt(ord as u64)),
            ("dominant_tone", dom),
        ]));
    }
    Json::obj([
        ("file", Json::str(path)),
        ("audio_streams", Json::Arr(rows)),
        (
            "note",
            Json::str(
                "tone index k = k-th audio track as written into the file by scripts/make-p01g-media.ps1",
            ),
        ),
    ])
}

/// Everything Media Foundation exposes about the streams of a file, in the order the media source lists them (Task 008, L-39).
fn streams(path: &str) -> Json {
    let pairs = |v: &[(String, String)]| {
        Json::Arr(
            v.iter()
                .map(|(k, x)| {
                    Json::obj([
                        ("key", Json::str(k.clone())),
                        ("value", Json::str(x.clone())),
                    ])
                })
                .collect(),
        )
    };
    match playback_poc::mfprobe::dump_source(path) {
        Ok(d) => Json::obj([
            ("file", Json::str(path)),
            ("presentation_attributes", pairs(&d.presentation_attributes)),
            (
                "streams_in_media_source_order",
                Json::Arr(
                    d.streams
                        .iter()
                        .map(|s| {
                            Json::obj([
                                ("position", Json::UInt(u64::from(s.position))),
                                ("selected_by_default", Json::Bool(s.selected_by_default)),
                                ("stream_attributes", pairs(&s.stream_attributes)),
                                ("media_type_attributes", pairs(&s.media_type_attributes)),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]),
        Err(e) => Json::obj([("file", Json::str(path)), ("error", Json::str(e))]),
    }
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn evidence_json(p: &VideoPlayer) -> Json {
    let (g, s) = p.decoder_frames();
    Json::obj([
        ("decoder_mft", Json::str(p.evidence.decoder_name.clone())),
        (
            "decoder_declares_d3d11_awareness",
            Json::Bool(p.evidence.d3d11_aware),
        ),
        (
            "output_subtype",
            Json::str(p.evidence.output_subtype.clone()),
        ),
        ("codec", Json::str(p.codec.clone())),
        ("size", Json::str(format!("{}x{}", p.size.0, p.size.1))),
        ("frames_as_gpu_textures", Json::UInt(g)),
        (
            "frames_in_system_memory_SOFTWARE_OR_COPY_PATH",
            Json::UInt(s),
        ),
        ("cpu_readback_of_full_frames", Json::Bool(false)),
        (
            "copies",
            Json::str(
                "decoder surface (GPU) -> 1 video-processor conversion to an off-screen BGRA target; no CPU copy of frames (test-mode id read = 256x16 luma strip only)",
            ),
        ),
    ])
}

fn video_stats_json(p: &VideoPlayer) -> Json {
    let s = &p.stats;
    Json::obj([
        ("presented", Json::UInt(s.presented)),
        ("dropped_late", Json::UInt(s.dropped_late)),
        ("stale_dropped", Json::UInt(s.stale)),
        (
            "system_memory_frames_not_presentable",
            Json::UInt(s.system_memory),
        ),
        ("lateness_ms", s.lateness_ms.to_json()),
        ("presentation_interval_ms", s.interval_ms.to_json()),
        ("present_gpu_submit_ms", s.present_ms.to_json()),
        (
            "seeks_cancelled_in_decoder",
            Json::UInt(p.seeks_cancelled()),
        ),
    ])
}

fn audio_stats_json(a: &AudioSet) -> Json {
    let s = a.stats.lock().unwrap_or_else(|e| e.into_inner());
    Json::obj([
        ("mixed_frames", Json::UInt(s.mixed_frames)),
        (
            "mixed_seconds",
            Json::Num(s.mixed_frames as f64 / f64::from(RATE)),
        ),
        (
            "underruns_per_track",
            Json::Arr(s.underruns.iter().map(|u| Json::UInt(*u)).collect()),
        ),
        (
            "underruns_per_track_after_first_second",
            Json::Arr(
                s.underruns_after_1s
                    .iter()
                    .map(|u| Json::UInt(*u))
                    .collect(),
            ),
        ),
        ("clipped_samples", Json::UInt(s.clipped)),
        ("ring_depth_ms_track0", s.ring_ms.to_json()),
        ("mixer_block_ms", s.block_ms.to_json()),
        ("mixer_lateness_ms", s.late_ms.to_json()),
        ("windows_100ms", Json::UInt(s.windows.len() as u64)),
        (
            "underrun_events_track_and_mixer_position_ms",
            Json::Arr(
                s.underrun_events
                    .iter()
                    .map(|(t, p)| Json::Arr(vec![Json::UInt(*t as u64), Json::UInt(*p)]))
                    .collect(),
            ),
        ),
        (
            "first_ts_after_start_or_seek_100ns",
            Json::Arr(
                s.first_ts
                    .iter()
                    .map(|v| v.map_or(Json::Null, |x| Json::Num(x as f64)))
                    .collect(),
            ),
        ),
        ("open_ms", Json::Num(a.open_ms)),
    ])
}

/// Mean tone amplitudes over the windows in `[from_s, to_s)` (100 ms windows).
fn phase_means(a: &AudioSet, from_s: f64, to_s: f64, tracks: usize) -> Vec<f64> {
    let s = a.stats.lock().unwrap_or_else(|e| e.into_inner());
    let (i0, i1) = (
        (from_s * 10.0) as usize,
        ((to_s * 10.0) as usize).min(s.windows.len()),
    );
    (0..tracks)
        .map(|k| {
            let v: Vec<f64> = s
                .windows
                .iter()
                .take(i1)
                .skip(i0)
                .map(|w| f64::from(w[k]))
                .collect();
            if v.is_empty() {
                f64::NAN
            } else {
                v.iter().sum::<f64>() / v.len() as f64
            }
        })
        .collect()
}

fn arr(v: &[f64]) -> Json {
    Json::Arr(v.iter().map(|x| Json::Num(*x)).collect())
}

fn inventory() -> Json {
    let mut codecs = Vec::new();
    for c in ["h264", "hevc", "vp9", "av1"] {
        let list = list_video_decoders(c).unwrap_or_default();
        codecs.push((
            c.to_string(),
            Json::Arr(
                list.into_iter()
                    .map(|(hw, n)| {
                        Json::obj([("hardware", Json::Bool(hw)), ("name", Json::str(n))])
                    })
                    .collect(),
            ),
        ));
    }
    let ad = capture_poc::gpuinfo::enumerate()
        .map(|l| capture_poc::gpuinfo::inventory_json(&l))
        .unwrap_or(Json::Null);
    Json::obj([
        (
            "backend",
            Json::str(
                "Windows Media Foundation Source Reader (system component; no extra library)",
            ),
        ),
        (
            "video_decoder_mfts_offered_by_media_foundation",
            Json::Obj(codecs),
        ),
        ("adapters", ad),
        (
            "note",
            Json::str(
                "registration is not proof of use: the decoder used for a file is reported per file by `info`/`play`",
            ),
        ),
    ])
}

fn info(path: &str, args: &[String]) -> Json {
    let fi = inspect(path);
    let streams = match &fi {
        Ok(f) => Json::Arr(
            f.streams
                .iter()
                .map(|s| {
                    Json::obj([
                        ("index", Json::UInt(u64::from(s.index))),
                        ("kind", Json::str(format!("{:?}", s.kind))),
                        ("subtype", Json::str(s.subtype.clone())),
                        ("size", Json::str(format!("{}x{}", s.size.0, s.size.1))),
                        ("fps", Json::str(format!("{}/{}", s.fps.0, s.fps.1))),
                        ("audio_channels", Json::UInt(u64::from(s.audio.0))),
                        ("audio_rate", Json::UInt(u64::from(s.audio.1))),
                    ])
                })
                .collect(),
        ),
        Err(_) => Json::Null,
    };
    let (open_ms, dur) = fi.as_ref().map_or((0.0, 0), |f| (f.open_ms, f.duration));
    let mut dec = Json::Null;
    let mut dec_err = Json::Null;
    if fi.as_ref().is_ok_and(|f| {
        f.streams
            .iter()
            .any(|s| s.kind == playback_poc::media::Kind::Video)
    }) {
        let g = gpu(args);
        match VideoSource::open(path, Some(&g)) {
            Ok(v) => {
                dec = Json::obj([
                    ("decoder_mft", Json::str(v.evidence.decoder_name.clone())),
                    ("d3d11_aware", Json::Bool(v.evidence.d3d11_aware)),
                    (
                        "output_subtype",
                        Json::str(v.evidence.output_subtype.clone()),
                    ),
                    ("open_and_negotiate_ms", Json::Num(v.open_ms)),
                ]);
            }
            Err(e) => dec_err = Json::str(e),
        }
    }
    Json::obj([
        ("file", Json::str(path)),
        ("opened", Json::Bool(fi.is_ok())),
        (
            "error",
            fi.as_ref()
                .err()
                .map_or(Json::Null, |e| Json::str(e.clone())),
        ),
        ("open_ms", Json::Num(open_ms)),
        ("duration_s", Json::Num(dur as f64 / 1e7)),
        ("streams", streams),
        ("video_decoder_negotiation", dec),
        ("video_decoder_error", dec_err),
    ])
}

fn play(path: &str, args: &[String]) -> Json {
    let secs = num(args, "--secs", 10.0);
    let tracks = num(args, "--tracks", 0.0) as usize;
    let paced = arg(args, "--paced").is_none_or(|v| v != "0");
    let ids = arg(args, "--ids").is_some_and(|v| v == "1");
    let start = (num(args, "--start", 0.0) * HNS_PER_S as f64) as i64;
    let sw = arg(args, "--sw").is_some_and(|v| v == "1");
    let audio_rt = arg(args, "--audio-realtime").is_none_or(|v| v != "0");
    let before = (sysinfo::handles(), sysinfo::private_bytes());
    let g = gpu(args);
    let clock = new_clock(start);
    let t_open = Instant::now();
    let mut vp = VideoPlayer::open(path, &g, !sw, ids, clock.clone()).unwrap_or_else(|e| fail(&e));
    let mut audio = if tracks > 0 {
        Some(
            AudioSet::open(path, tracks, start, clock.clone(), reverse(path, args))
                .unwrap_or_else(|e| fail(&e)),
        )
    } else {
        None
    };
    if let Some(a) = audio.as_mut() {
        a.start_mixer(MixerCfg {
            realtime: audio_rt,
            ..MixerCfg::default()
        })
        .unwrap_or_else(|e| fail(&e));
    }
    if start > 0 {
        vp.seek(start, true);
    }
    // first visible frame
    let mut first_frame_ms = None;
    let mut resumed = false;
    let t_run = Instant::now();
    let mut id_errors = 0u64;
    let mut ids_seen = 0u64;
    let mut last_id: Option<u32> = None;
    let mut id_jumps = 0u64;
    let mut eos = false;
    loop {
        let paced_now = paced && resumed;
        match vp
            .step(Duration::from_millis(500), paced_now)
            .unwrap_or_else(|e| fail(&e))
        {
            Event::Presented { id, ts, .. } => {
                if first_frame_ms.is_none() {
                    first_frame_ms = Some(ms(t_open));
                    if let Ok(mut c) = clock.lock() {
                        c.seek(ts, Instant::now());
                        c.resume(Instant::now());
                    }
                    resumed = true;
                }
                if let Some(i) = id {
                    ids_seen += 1;
                    let expect = (ts as f64 * 60.0 / 1e7).round() as i64;
                    if i64::from(i) != expect {
                        id_errors += 1;
                    }
                    if let Some(l) = last_id
                        && i != l + 1
                    {
                        id_jumps += 1;
                    }
                    last_id = Some(i);
                }
            }
            Event::EndOfStream => {
                eos = true;
                break;
            }
            _ => {}
        }
        if resumed && t_run.elapsed().as_secs_f64() >= secs {
            break;
        }
        if first_frame_ms.is_none() && t_open.elapsed().as_secs() > 20 {
            fail("no frame within 20 s");
        }
    }
    let wall = t_run.elapsed().as_secs_f64();
    let ev = evidence_json(&vp);
    let vs = video_stats_json(&vp);
    let au = audio.as_mut().map(|a| {
        a.close();
        audio_stats_json(a)
    });
    drop(audio);
    vp.close();
    let after = (sysinfo::handles(), sysinfo::private_bytes());
    Json::obj([
        ("file", Json::str(path)),
        ("gpu", Json::str(g.adapter.clone())),
        ("paced", Json::Bool(paced)),
        ("software_forced", Json::Bool(sw)),
        (
            "first_frame_ms_from_open",
            first_frame_ms.map_or(Json::Null, Json::Num),
        ),
        ("wall_s", Json::Num(wall)),
        ("reached_end_of_stream", Json::Bool(eos)),
        ("video", vs),
        ("decode_evidence", ev),
        (
            "id_check",
            Json::obj([
                ("ids_read", Json::UInt(ids_seen)),
                ("id_errors", Json::UInt(id_errors)),
                ("id_discontinuities", Json::UInt(id_jumps)),
            ]),
        ),
        ("audio", au.unwrap_or(Json::Null)),
        (
            "process_before",
            Json::obj([
                ("handles", Json::UInt(u64::from(before.0))),
                ("private_mib", Json::Num(before.1 as f64 / 1_048_576.0)),
            ]),
        ),
        (
            "process_after",
            Json::obj([
                ("handles", Json::UInt(u64::from(after.0))),
                ("private_mib", Json::Num(after.1 as f64 / 1_048_576.0)),
            ]),
        ),
    ])
}

fn seek_bench(path: &str, args: &[String]) -> Json {
    let n = num(args, "--n", 100.0) as usize;
    let accurate = arg(args, "--mode").is_none_or(|m| m != "key");
    let burst = num(args, "--burst", 0.0) as usize;
    let mut seed = num(args, "--seed", 1.0) as u64 * 2_654_435_761 + 12345;
    let g = gpu(args);
    let fi = inspect(path).unwrap_or_else(|e| fail(&e));
    let dur = fi.duration;
    let mut vp = VideoPlayer::open(path, &g, true, true, new_clock(0)).unwrap_or_else(|e| fail(&e));
    // Task 021: `--prove` applies the same policy as the product: the preroll step back is skipped only when `gop::prove_access_points` proves every sync sample
    let report = args.iter().any(|a| a == "--prove").then(|| {
        edit_core::gop::access_report(
            std::path::Path::new(path),
            &std::sync::atomic::AtomicBool::new(false),
        )
    });
    let proof = report.as_ref().map(|r| r.0.clone());
    if proof.as_ref().is_some_and(|p| p.is_proven()) {
        vp.set_closed_gop(true);
    }
    // Task 022 (L-150): the product's exact-seek class of the stream (gradual refresh = bounded sequential decoding or refusal)
    if let Some((_, class)) = &report {
        vp.set_exact_class(*class);
    }
    // the synthetic media are 60 fps (30 with `--fps 30`, Task 021 media) and the strip counts frames at that rate; container metadata can differ (MKV
    // reported 30 fps), so the expected frame is computed from the stated rate, never from the metadata
    let fps_stated = num(args, "--fps", 60.0).max(1.0);
    let first_at_or_after = args.iter().any(|a| a == "--first-at-or-after");
    let period = (HNS_PER_S as f64 / fps_stated).round() as i64;
    // warm-up: first frame; its timestamp vs its frame number gives the container's timestamp OFFSET (MKV copy: about +21 ms), which the
    // expected frames are computed against
    vp.seek(0, true);
    let offset;
    loop {
        if let Event::Presented { ts, id, .. } = vp
            .step(Duration::from_secs(5), false)
            .unwrap_or_else(|e| fail(&e))
        {
            offset = ts - i64::from(id.unwrap_or(0)) * period;
            break;
        }
    }
    let mut lat = Hist::millis();
    let (mut wrong, mut total, mut off_by) = (0u64, 0u64, Hist::new(0.0, 4000.0, 1.0));
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..n {
        // targets lie a QUARTER FRAME after a frame boundary of the container timeline, so that the millisecond rounding of container timestamps
        // (MKV) cannot move the expected frame; the report states this
        let quant = |t: i64| offset + ((t - offset) / period) * period + period / 4;
        let target = quant(
            ((rnd() % ((dur - 4 * HNS_PER_S).max(HNS_PER_S) as u64)) as i64 + 2 * HNS_PER_S)
                .min(dur - 2 * HNS_PER_S),
        );
        let t0 = Instant::now();
        let mut final_target = target;
        for k in 0..=burst {
            let tg = if k == burst {
                target
            } else {
                quant(
                    ((rnd() % ((dur - 4 * HNS_PER_S).max(HNS_PER_S) as u64)) as i64)
                        + 2 * HNS_PER_S,
                )
            };
            final_target = tg;
            vp.seek(tg, accurate);
            if k < burst {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let t_req = if burst > 0 { Instant::now() } else { t0 };
        let _ = t_req;
        loop {
            match vp
                .step(Duration::from_secs(10), false)
                .unwrap_or_else(|e| fail(&e))
            {
                Event::Presented { id, .. } => {
                    lat.add(ms(t0));
                    total += 1;
                    let tf = (final_target - offset) as f64 / period as f64;
                    let expected = if accurate && first_at_or_after {
                        // Task 021: the exact seek of the player delivers the first frame NOT EARLIER than the target (as `player::seek` does)
                        tf.ceil() as i64
                    } else if accurate {
                        (tf - 0.5).ceil() as i64
                    } else {
                        ((tf / 60.0).floor() * 60.0) as i64
                    };
                    match id {
                        Some(i) => {
                            let d = (i64::from(i) - expected).unsigned_abs();
                            off_by.add(d as f64);
                            if d != 0 {
                                wrong += 1;
                                if args.iter().any(|a| a == "--show-wrong") {
                                    eprintln!(
                                        "wrong: target frame {tf:.2} expected {expected} got {i}"
                                    );
                                }
                            }
                        }
                        None => wrong += 1,
                    }
                    break;
                }
                Event::EndOfStream => {
                    wrong += 1;
                    total += 1;
                    break;
                }
                Event::Idle => fail("no frame after a seek within 10 s"),
                _ => {}
            }
        }
    }
    Json::obj([
        ("file", Json::str(path)),
        ("gpu", Json::str(g.adapter.clone())),
        (
            "container_timestamp_offset_ms",
            Json::Num(offset as f64 / 1e4),
        ),
        (
            "mode",
            Json::str(if accurate {
                "accurate (decode forward from the keyframe)"
            } else {
                "keyframe (nearest keyframe before the target)"
            }),
        ),
        ("seeks", Json::UInt(total)),
        (
            "access_proof",
            Json::str(
                proof
                    .as_ref()
                    .map_or_else(|| "not requested".to_string(), |p| format!("{p:?}")),
            ),
        ),
        ("burst_requests_per_seek", Json::UInt(burst as u64 + 1)),
        ("latency_to_converted_frame_ms", lat.to_json()),
        ("wrong_frame_count", Json::UInt(wrong)),
        ("frame_number_error", off_by.to_json()),
        ("video", video_stats_json(&vp)),
        ("decode_evidence", evidence_json(&vp)),
        (
            "note",
            Json::str(
                "latency = request -> frame converted on the GPU (no window, no vsync); accuracy = frame number read from the id strip vs the expected frame",
            ),
        ),
    ])
}

/// Task 022 (L-150, B1): deterministic exact seeks to the listed frame numbers (`--frames 180,181,...`) and, with `--sequence START,COUNT`, a sequential
/// read of COUNT frames after an exact seek to START. Each row = the frame number read from the pixel strip. Preroll comes from `MF_SEEK_PREROLL_MS`
/// (experiments) or the product policy (`--prove`).
fn seek_list(path: &str, args: &[String]) -> Json {
    let g = gpu(args);
    let mut vp = VideoPlayer::open(path, &g, true, true, new_clock(0)).unwrap_or_else(|e| fail(&e));
    if args.iter().any(|a| a == "--prove") {
        let (proof, class) = edit_core::gop::access_report(
            std::path::Path::new(path),
            &std::sync::atomic::AtomicBool::new(false),
        );
        if proof.is_proven() {
            vp.set_closed_gop(true);
        }
        vp.set_exact_class(class);
    }
    let fps_stated = num(args, "--fps", 30.0).max(1.0);
    let period = (HNS_PER_S as f64 / fps_stated).round() as i64;
    vp.seek(0, true);
    let first_deadline = Instant::now() + Duration::from_secs(30);
    let offset = loop {
        match vp
            .step(Duration::from_secs(5), false)
            .unwrap_or_else(|e| fail(&e))
        {
            Event::Presented { ts, id, .. } => break ts - i64::from(id.unwrap_or(0)) * period,
            Event::EndOfStream => fail("the stream ended before the first frame"),
            _ if Instant::now() > first_deadline => fail("no first frame within 30 s"),
            _ => {}
        }
    };
    let mut rows = Vec::new();
    let mut wrong = 0u64;
    let list: Vec<i64> = arg(args, "--frames")
        .unwrap_or_default()
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    for f in list {
        if args.iter().any(|a| a == "--fast-between") {
            vp.seek(0, false);
            let _ = vp.step(Duration::from_secs(5), false);
        }
        let target = offset + f * period - period / 4;
        vp.seek(target, true);
        let got = loop {
            match vp
                .step(Duration::from_secs(10), false)
                .unwrap_or_else(|e| fail(&e))
            {
                Event::Presented { id, .. } => break id.map(i64::from),
                Event::EndOfStream | Event::Idle => break None,
                _ => {}
            }
        };
        if got != Some(f) {
            wrong += 1;
        }
        let outcome = vp
            .seek_report()
            .map_or_else(|| "none".to_string(), |r| format!("{:?}", r.outcome));
        rows.push(Json::obj([
            ("target_frame", Json::Num(f as f64)),
            ("got", Json::Num(got.unwrap_or(-1) as f64)),
            ("outcome", Json::str(&outcome)),
        ]));
    }
    let mut seq = Vec::new();
    let mut seq_wrong = 0u64;
    if let Some(spec) = arg(args, "--sequence") {
        let mut it = spec.split(',').filter_map(|v| v.trim().parse::<i64>().ok());
        let (start, count) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
        vp.seek(offset + start * period - period / 4, true);
        let mut expect = start;
        while (seq.len() as i64) < count {
            match vp
                .step(Duration::from_secs(10), false)
                .unwrap_or_else(|e| fail(&e))
            {
                Event::Presented { id, .. } => {
                    let got = id.map(i64::from).unwrap_or(-1);
                    if got != expect {
                        seq_wrong += 1;
                    }
                    seq.push(Json::Num(got as f64));
                    expect += 1;
                }
                Event::EndOfStream | Event::Idle => break,
                _ => {}
            }
        }
    }
    // `--raw FRAME,COUNT`: a FAST seek (SetCurrentPosition without preroll) to FRAME, then COUNT delivered frames as (frame index from the PTS, id from the strip)
    let mut raw = Vec::new();
    if let Some(spec) = arg(args, "--raw") {
        let mut it = spec.split(',').filter_map(|v| v.trim().parse::<i64>().ok());
        let (start, count) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
        vp.seek(offset + start * period + period / 4, false);
        while (raw.len() as i64) < count {
            match vp
                .step(Duration::from_secs(10), false)
                .unwrap_or_else(|e| fail(&e))
            {
                Event::Presented { ts, id, .. } => {
                    let idx = ((ts - offset) as f64 / period as f64).round() as i64;
                    raw.push(Json::Arr(vec![
                        Json::Num(idx as f64),
                        Json::Num(id.map_or(-1.0, f64::from)),
                    ]));
                }
                Event::EndOfStream | Event::Idle => break,
                _ => {}
            }
        }
    }
    Json::obj([
        ("file", Json::str(path)),
        ("raw_after_fast_seek", Json::Arr(raw)),
        (
            "preroll_env",
            Json::str(std::env::var("MF_SEEK_PREROLL_MS").unwrap_or_default()),
        ),
        ("exact_seeks", Json::Arr(rows)),
        ("wrong_exact", Json::UInt(wrong)),
        ("sequence_ids", Json::Arr(seq)),
        ("wrong_sequence", Json::UInt(seq_wrong)),
    ])
}

fn first_frame(path: &str, args: &[String]) -> Json {
    let n = num(args, "--n", 20.0) as usize;
    let g = gpu(args);
    let (mut open_h, mut first_h) = (Hist::millis(), Hist::millis());
    let mut dec = Json::Null;
    for i in 0..n {
        let t0 = Instant::now();
        let mut vp =
            VideoPlayer::open(path, &g, true, false, new_clock(0)).unwrap_or_else(|e| fail(&e));
        open_h.add(ms(t0));
        vp.seek(0, true);
        loop {
            if matches!(
                vp.step(Duration::from_secs(5), false)
                    .unwrap_or_else(|e| fail(&e)),
                Event::Presented { .. }
            ) {
                break;
            }
        }
        first_h.add(ms(t0));
        if i == 0 {
            dec = evidence_json(&vp);
        }
    }
    Json::obj([
        ("file", Json::str(path)),
        ("opens", Json::UInt(n as u64)),
        ("open_ms", open_h.to_json()),
        ("time_to_first_converted_frame_ms", first_h.to_json()),
        ("decode_evidence_first_open", dec),
    ])
}

fn resume_bench(path: &str, args: &[String]) -> Json {
    let n = num(args, "--n", 20.0) as usize;
    let g = gpu(args);
    let clock = new_clock(0);
    let mut vp =
        VideoPlayer::open(path, &g, true, false, clock.clone()).unwrap_or_else(|e| fail(&e));
    vp.seek(0, true);
    let mut h = Hist::millis();
    for k in 0..n {
        // play ~1 s, pause (clock frozen, nothing consumed), wait, resume, time the next presented frame
        let start_ts = (k as i64 + 2) * 3 * HNS_PER_S;
        vp.seek(start_ts, true);
        let mut first = true;
        let t_play = Instant::now();
        while t_play.elapsed() < Duration::from_millis(1000) {
            if let Event::Presented { ts, .. } = vp
                .step(Duration::from_millis(200), !first)
                .unwrap_or_else(|e| fail(&e))
                && first
            {
                if let Ok(mut c) = clock.lock() {
                    c.seek(ts, Instant::now());
                    c.resume(Instant::now());
                }
                first = false;
            }
        }
        if let Ok(mut c) = clock.lock() {
            c.pause(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(300));
        let t_resume = Instant::now();
        if let Ok(mut c) = clock.lock() {
            c.resume(Instant::now());
        }
        loop {
            if matches!(
                vp.step(Duration::from_secs(2), true)
                    .unwrap_or_else(|e| fail(&e)),
                Event::Presented { .. }
            ) {
                h.add(ms(t_resume));
                break;
            }
        }
    }
    Json::obj([
        ("file", Json::str(path)),
        ("resumes", Json::UInt(n as u64)),
        ("resume_to_next_presented_frame_ms", h.to_json()),
        ("video", video_stats_json(&vp)),
    ])
}

fn switch(a: &str, b: &str, args: &[String]) -> Json {
    let n = num(args, "--n", 50.0) as usize;
    let g = gpu(args);
    // warm-up: the first open of each clip allocates once (device, Media Foundation, decoder); it is not part of the baseline
    for path in [a, b] {
        let mut vp =
            VideoPlayer::open(path, &g, true, false, new_clock(0)).unwrap_or_else(|e| fail(&e));
        vp.seek(0, true);
        let _ = vp.step(Duration::from_secs(5), false);
    }
    let before = (sysinfo::handles(), sysinfo::private_bytes());
    let mut h = Hist::millis();
    let mut series = Vec::new();
    for i in 0..n {
        let path = if i % 2 == 0 { a } else { b };
        let t0 = Instant::now();
        let mut vp =
            VideoPlayer::open(path, &g, true, false, new_clock(0)).unwrap_or_else(|e| fail(&e));
        vp.seek(0, true);
        loop {
            if matches!(
                vp.step(Duration::from_secs(5), false)
                    .unwrap_or_else(|e| fail(&e)),
                Event::Presented { .. }
            ) {
                break;
            }
        }
        h.add(ms(t0));
        drop(vp); // switching away: the previous clip is released before the next one is shown
        if i % 10 == 9 {
            series.push(Json::obj([
                ("after_switches", Json::UInt(i as u64 + 1)),
                ("handles", Json::UInt(u64::from(sysinfo::handles()))),
                (
                    "private_mib",
                    Json::Num(sysinfo::private_bytes() as f64 / 1_048_576.0),
                ),
            ]));
        }
    }
    let after = (sysinfo::handles(), sysinfo::private_bytes());
    Json::obj([
        ("files", Json::Arr(vec![Json::str(a), Json::str(b)])),
        ("switches", Json::UInt(n as u64)),
        ("switch_to_first_frame_ms", h.to_json()),
        ("series", Json::Arr(series)),
        (
            "handles_before_after",
            Json::Arr(vec![
                Json::UInt(u64::from(before.0)),
                Json::UInt(u64::from(after.0)),
            ]),
        ),
        (
            "private_mib_before_after",
            Json::Arr(vec![
                Json::Num(before.1 as f64 / 1_048_576.0),
                Json::Num(after.1 as f64 / 1_048_576.0),
            ]),
        ),
    ])
}

fn cycle(path: &str, args: &[String]) -> Json {
    let n = num(args, "--n", 50.0) as usize;
    let audio = num(args, "--audio", 2.0) as usize;
    let new_gpu = arg(args, "--new-gpu").is_some_and(|v| v == "1");
    let immediate = arg(args, "--immediate").is_some_and(|v| v == "1");
    let with_video = arg(args, "--video").is_none_or(|v| v != "0");
    let mut g = gpu(args);
    let mut series = Vec::new();
    let mut h = Hist::millis();
    let mut bytes_at = Vec::new();
    // cycle 0 is a WARM-UP (first use of the device, Media Foundation and the decoder allocates once); it is not part of the baseline
    let mut before = (0u32, 0u64);
    for i in 0..=n {
        if i == 1 {
            before = (sysinfo::handles(), sysinfo::private_bytes());
        }
        if new_gpu && i > 0 {
            g = gpu(args);
        }
        let t0 = Instant::now();
        {
            let clock = new_clock(0);
            let mut vp = if with_video {
                Some(
                    VideoPlayer::open(path, &g, true, false, clock.clone())
                        .unwrap_or_else(|e| fail(&e)),
                )
            } else {
                None
            };
            let mut au = if audio > 0 {
                Some(
                    AudioSet::open(path, audio, 0, clock.clone(), reverse(path, args))
                        .unwrap_or_else(|e| fail(&e)),
                )
            } else {
                None
            };
            if let Some(a) = au.as_mut() {
                a.start_mixer(MixerCfg {
                    realtime: false,
                    max_frames: 48_000 / 2,
                    ..MixerCfg::default()
                })
                .unwrap_or_else(|e| fail(&e));
            }
            if let Some(v) = vp.as_mut() {
                v.seek(0, true);
            }
            let mut got = 0;
            // `--immediate 1` = cancel while opening: the player is dropped right after the open, without waiting for a frame
            while !immediate && with_video && got < 30 {
                if let Some(v) = vp.as_mut()
                    && matches!(
                        v.step(Duration::from_secs(5), false)
                            .unwrap_or_else(|e| fail(&e)),
                        Event::Presented { .. }
                    )
                {
                    got += 1;
                }
            }
            if let Some(a) = au.as_mut() {
                if !immediate {
                    a.join_mixer();
                }
                a.close();
            }
            if arg(args, "--flush-d3d").is_some_and(|v| v == "1") {
                g.flush_and_clear();
            }
        }
        if i == 0 {
            continue;
        }
        h.add(ms(t0));
        bytes_at.push(sysinfo::private_bytes());
        if i % 10 == 0 || i == 1 {
            series.push(Json::obj([
                ("after_cycles", Json::UInt(i as u64)),
                ("handles", Json::UInt(u64::from(sysinfo::handles()))),
                (
                    "private_mib",
                    Json::Num(sysinfo::private_bytes() as f64 / 1_048_576.0),
                ),
            ]));
        }
    }
    let after = (sysinfo::handles(), sysinfo::private_bytes());
    let growth_per_cycle = if bytes_at.len() > 10 {
        (bytes_at[bytes_at.len() - 1] as f64 - bytes_at[9] as f64)
            / (bytes_at.len() as f64 - 10.0)
            / 1_048_576.0
    } else {
        f64::NAN
    };
    Json::obj([
        ("file", Json::str(path)),
        ("cycles", Json::UInt(n as u64)),
        ("warmup_cycles_excluded", Json::UInt(1)),
        ("audio_tracks_per_cycle", Json::UInt(audio as u64)),
        ("video", Json::Bool(with_video)),
        ("new_gpu_device_each_cycle", Json::Bool(new_gpu)),
        ("cancel_right_after_open", Json::Bool(immediate)),
        ("cycle_ms", h.to_json()),
        ("series", Json::Arr(series)),
        (
            "handles_before_after",
            Json::Arr(vec![
                Json::UInt(u64::from(before.0)),
                Json::UInt(u64::from(after.0)),
            ]),
        ),
        (
            "private_mib_before_after",
            Json::Arr(vec![
                Json::Num(before.1 as f64 / 1_048_576.0),
                Json::Num(after.1 as f64 / 1_048_576.0),
            ]),
        ),
        (
            "private_mib_growth_per_cycle_after_10_cycles",
            Json::Num(growth_per_cycle),
        ),
        (
            "private_mib_after_each_cycle",
            Json::Arr(
                bytes_at
                    .iter()
                    .map(|b| Json::Num(*b as f64 / 1_048_576.0))
                    .collect(),
            ),
        ),
    ])
}

/// Diagnostic of the per-cycle memory growth: repeats ONE component (`--what presenter|decoder|decoder-sw|device|vp-only`) and prints private bytes after each repeat.
fn leak_probe(path: &str, args: &[String]) -> Json {
    let n = num(args, "--n", 20.0) as usize;
    let what = arg(args, "--what").unwrap_or_else(|| "presenter".into());
    let g = gpu(args);
    let mut series = Vec::new();
    for i in 0..=n {
        match what.as_str() {
            "presenter" => {
                let p = playback_poc::sink::Presenter::new(&g, (1920, 1080), (60, 1))
                    .unwrap_or_else(|e| fail(&e));
                drop(p);
            }
            "decoder" | "decoder-sw" => {
                let mut v =
                    VideoSource::open(path, if what == "decoder" { Some(&g) } else { None })
                        .unwrap_or_else(|e| fail(&e));
                for _ in 0..5 {
                    let _ = v.read_next();
                }
            }
            "device" => {
                let d = gpu(args);
                drop(d);
            }
            "texture" | "enum" | "vp" => {
                playback_poc::sink::probe_create(&g, &what).unwrap_or_else(|e| fail(&e))
            }
            _ => fail("--what presenter|decoder|decoder-sw|device"),
        }
        if arg(args, "--flush").is_some_and(|v| v == "1") {
            g.flush_and_clear();
        }
        if i > 0 {
            series.push(Json::Num(sysinfo::private_bytes() as f64 / 1_048_576.0));
        }
    }
    Json::obj([
        ("what", Json::str(what)),
        ("private_mib_after_each_repeat", Json::Arr(series)),
    ])
}

fn mix(path: &str, args: &[String]) -> Json {
    let tracks = num(args, "--tracks", 2.0) as usize;
    let scenario = arg(args, "--scenario").unwrap_or_else(|| "basic".into());
    let realtime = arg(args, "--realtime").is_some_and(|v| v == "1");
    let secs = num(args, "--secs", 10.0);
    let clock = new_clock(0);
    let before = (sysinfo::handles(), sysinfo::private_bytes());
    let mut a = AudioSet::open(path, tracks, 0, clock.clone(), reverse(path, args))
        .unwrap_or_else(|e| fail(&e));
    let f = |s: f64| (s * f64::from(RATE)) as u64;
    let mut events = Vec::new();
    let max_frames;
    match scenario.as_str() {
        "controls" => {
            events = vec![
                (f(2.0), MixEvent::Mute(1.min(tracks - 1), true)),
                (f(4.0), MixEvent::Mute(1.min(tracks - 1), false)),
                (f(4.0), MixEvent::Gain(0, 0.5)),
                (f(6.0), MixEvent::Gain(0, 1.0)),
                (f(6.0), MixEvent::Gain(2.min(tracks - 1), 16.0)),
                (f(8.0), MixEvent::Gain(2.min(tracks - 1), 1.0)),
            ];
            max_frames = f(10.0);
        }
        _ => max_frames = f(secs),
    }
    let t_start = Instant::now();
    a.start_mixer(MixerCfg {
        realtime,
        events,
        max_frames,
        position_probe: false,
    })
    .unwrap_or_else(|e| fail(&e));
    if realtime && let Ok(mut c) = clock.lock() {
        c.resume(Instant::now());
    }
    let mut seek_info = Json::Null;
    if scenario == "seek" {
        // let it run 3 s, seek to 40 s, run 3 more seconds; positions of the tracks after the seek must agree
        std::thread::sleep(Duration::from_secs(if realtime { 3 } else { 1 }));
        let t_seek = Instant::now();
        a.seek(40 * HNS_PER_S);
        std::thread::sleep(Duration::from_millis(if realtime { 3000 } else { 1500 }));
        let s = a.stats.lock().unwrap_or_else(|e| e.into_inner());
        let firsts: Vec<i64> = s.first_ts.iter().flatten().copied().collect();
        let spread = firsts
            .iter()
            .max()
            .zip(firsts.iter().min())
            .map_or(0, |(x, y)| x - y);
        seek_info = Json::obj([
            ("seek_target_s", Json::Num(40.0)),
            (
                "first_ts_after_seek_s",
                Json::Arr(
                    s.first_ts
                        .iter()
                        .map(|v| v.map_or(Json::Null, |x| Json::Num(x as f64 / 1e7)))
                        .collect(),
                ),
            ),
            ("spread_between_tracks_ms", Json::Num(spread as f64 / 1e4)),
            ("seek_to_check_ms", Json::Num(ms(t_seek))),
        ]);
        drop(s);
        a.close();
    } else {
        a.join_mixer();
    }
    let wall = t_start.elapsed().as_secs_f64();
    let stats = audio_stats_json(&a);
    let mut phases = Vec::new();
    if scenario == "controls" {
        for (name, from, to) in [
            ("P0 all on", 0.3, 1.8),
            ("P1 track1 muted", 2.3, 3.8),
            ("P2 track0 gain 0.5, track1 back", 4.3, 5.8),
            ("P3 track2 gain 16 (over-gain)", 6.3, 7.8),
            ("P4 back to unity", 8.3, 9.8),
        ] {
            phases.push(Json::obj([
                ("phase", Json::str(name)),
                (
                    "tone_amplitudes_mean",
                    arr(&phase_means(&a, from, to, tracks.min(8))),
                ),
            ]));
        }
    } else if scenario == "basic" {
        phases.push(Json::obj([
            ("phase", Json::str("whole run, after 0.3 s")),
            (
                "tone_amplitudes_mean",
                arr(&phase_means(&a, 0.3, secs - 0.2, tracks.min(8))),
            ),
        ]));
    }
    a.close();
    let after = (sysinfo::handles(), sysinfo::private_bytes());
    Json::obj([
        ("file", Json::str(path)),
        ("tracks", Json::UInt(tracks as u64)),
        ("scenario", Json::str(scenario)),
        ("realtime", Json::Bool(realtime)),
        ("wall_s", Json::Num(wall)),
        ("audio", stats),
        ("phases", Json::Arr(phases)),
        ("seek", seek_info),
        ("expected_tone_amplitude_unity", Json::Num(0.0884)),
        (
            "expected_tone_amplitude_note",
            Json::str(
                "0.125 (lavfi sine default 1/8) x 0.707 (mono tone upmixed to stereo at -3 dB) = 0.0884 per channel, before AAC",
            ),
        ),
        (
            "clock",
            Json::str(
                "system clock (no audio device); sync with a hardware audio clock is NOT examined",
            ),
        ),
        (
            "process_before_after",
            Json::Arr(vec![
                Json::UInt(u64::from(before.0)),
                Json::UInt(u64::from(after.0)),
                Json::Num(before.1 as f64 / 1_048_576.0),
                Json::Num(after.1 as f64 / 1_048_576.0),
            ]),
        ),
    ])
}

fn bad(dir: &str) -> Json {
    let mut rows = Vec::new();
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    names.push(format!("{dir}/does-not-exist.mp4"));
    names.sort();
    for p in names {
        let path = p.clone();
        let t0 = Instant::now();
        let h = std::thread::spawn(move || {
            let r = inspect(&path).map(|f| f.streams.len());
            let g = Gpu::new(None);
            let v = g.and_then(|g| {
                VideoSource::open(&path, Some(&g))
                    .and_then(|mut v| v.read_next().map(|f| f.is_some()))
            });
            let a = AudioSource::open(&path, 0, false)
                .and_then(|mut a| a.read_next().map(|b| b.is_some()));
            (r, v, a)
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        while !h.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let (outcome, detail) = if !h.is_finished() {
            ("HANG (not joined)".to_string(), String::new())
        } else {
            match h.join() {
                Ok((r, v, a)) => (
                    "returned".to_string(),
                    format!("inspect={r:?} video_first_frame={v:?} audio_first_block={a:?}"),
                ),
                Err(_) => ("PANIC".to_string(), String::new()),
            }
        };
        rows.push(Json::obj([
            (
                "file",
                Json::str(
                    Path::new(&p)
                        .file_name()
                        .map_or(p.clone(), |f| f.to_string_lossy().to_string()),
                ),
            ),
            ("outcome", Json::str(outcome)),
            ("detail", Json::str(detail)),
            ("ms", Json::Num(ms(t0))),
        ]));
    }
    Json::obj([("cases", Json::Arr(rows))])
}

/// Class of one 100 ms window of a position-coded track (see `mixr`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WinClass {
    /// Expected tone present with the expected level, no other candidate frequency.
    Correct,
    /// Nothing audible although something was expected (decoder warm-up after a seek, late start).
    Silent,
    /// The expected tone is present but below 80% of the expected level and no other candidate frequency is (partly filled window right after a seek).
    Partial,
    /// A tone of ANOTHER segment/track is present (stale data, wrong position, shifted identity) or the level is wrong.
    Wrong,
}

fn classify(w: &[f32; 8], seg: usize, expect: f32) -> WinClass {
    let others = w
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != seg)
        .map(|(_, v)| *v)
        .fold(0.0f32, f32::max);
    if expect <= 0.0 {
        return if w.iter().all(|v| *v <= 0.012) {
            WinClass::Correct
        } else {
            WinClass::Wrong
        };
    }
    if others > 0.02 || w[seg] > expect * 1.3 {
        WinClass::Wrong
    } else if w[seg] >= expect * 0.8 {
        WinClass::Correct
    } else if w.iter().all(|v| *v <= 0.012) {
        WinClass::Silent
    } else if w[seg] > 0.012 {
        WinClass::Partial
    } else {
        WinClass::Wrong
    }
}

/// G09R: position-coded multitrack check (track k at media time t carries `300 + 200 k + 25 * ((t / 4 s) mod 8)` Hz).
/// `--scenario seek` seeks to `--seeks` while track 0 has gain 0.5 and track 1 is muted and checks the mixed output window by window;
/// `--scenario offset` checks that a track whose container offset is `--offsets` seconds stays silent until then (no zeroing of the offset).
fn mixr(path: &str, args: &[String]) -> Json {
    let tracks = num(args, "--tracks", 2.0) as usize;
    let scenario = arg(args, "--scenario").unwrap_or_else(|| "seek".into());
    let seeks: Vec<f64> = arg(args, "--seeks")
        .unwrap_or_else(|| "22.0,1.0,13.0,30.0,9.0,25.0,0".into())
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    let offsets: Vec<f64> = arg(args, "--offsets")
        .unwrap_or_default()
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    let clock = new_clock(0);
    let mut a = AudioSet::open(path, tracks, 0, clock.clone(), reverse(path, args))
        .unwrap_or_else(|e| fail(&e));
    if scenario == "seek" {
        a.tracks[0].set_gain(0.5);
        if tracks > 1 {
            a.tracks[1].set_muted(true);
        }
    }
    a.start_mixer(MixerCfg {
        realtime: true,
        max_frames: 0,
        position_probe: true,
        ..MixerCfg::default()
    })
    .unwrap_or_else(|e| fail(&e));
    if let Ok(mut c) = clock.lock() {
        c.resume(Instant::now());
    }
    let seg_frames = 4 * u64::from(RATE);
    let mut seek_rows = Vec::new();
    let (mut wrong_total, mut post_warm_bad_total, mut checked_total) = (0u64, 0u64, 0u64);
    let (mut stale_total, mut bad200_total) = (0u64, 0u64);
    let mut offsets_json = Json::Null;
    let mut offset_failures = 0u64;
    let mut dump_rows: Vec<Json> = Vec::new();
    // mono sources are upmixed by Media Foundation without attenuation: 0.125 per channel (the stereo files of Task 007 measured 0.0884)
    let level = num(args, "--level", 0.125) as f32;
    let expect_for = |k: usize| -> f32 {
        match k {
            0 => level * 0.5,
            1 => 0.0,
            _ => level,
        }
    };
    let snapshot = |a: &AudioSet| -> Vec<(u64, Vec<[f32; 8]>)> {
        a.stats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pos_windows
            .clone()
    };
    if scenario == "seek" {
        std::thread::sleep(Duration::from_millis(1200));
        for &t in &seeks {
            let t_frames = (t * f64::from(RATE)) as u64;
            let before = snapshot(&a);
            let skip = before.len();
            // segment of the position just before the seek: its frequency must NOT show up at the new position (stale samples)
            let old_seg = before.last().map(|(p, _)| ((p / seg_frames) % 8) as usize);
            a.seek((t * HNS_PER_S as f64) as i64);
            std::thread::sleep(Duration::from_millis(1300));
            let all = snapshot(&a);
            let (mut correct, mut silent, mut wrong, mut post_warm_bad, mut checked) =
                (0u64, 0u64, 0u64, 0u64, 0u64);
            let mut first_correct_ms: Option<f64> = None;
            let (mut stale, mut bad200) = (0u64, 0u64);
            for (pos, amps) in all.iter().skip(skip) {
                // only windows after the position reset, one second of media time, entirely inside one segment
                if *pos < t_frames || *pos >= t_frames + u64::from(RATE) + 4800 {
                    continue;
                }
                if pos / seg_frames != (pos + 4799) / seg_frames {
                    continue;
                }
                let seg = ((pos / seg_frames) % 8) as usize;
                if arg(args, "--dump").is_some() && dump_rows.len() < 14 {
                    dump_rows.push(Json::str(format!(
                        "t={:.3}s seg={} amps={}",
                        *pos as f64 / f64::from(RATE),
                        seg,
                        amps.iter()
                            .map(|w| w
                                .iter()
                                .map(|v| format!("{v:.3}"))
                                .collect::<Vec<_>>()
                                .join(" "))
                            .collect::<Vec<_>>()
                            .join(" | ")
                    )));
                }
                let rel_ms = (*pos - t_frames) as f64 * 1000.0 / f64::from(RATE);
                let mut window_all_correct = true;
                if let Some(o) = old_seg
                    && o.abs_diff(seg) >= 3
                    && rel_ms < 1000.0
                {
                    for (k, w) in amps.iter().enumerate() {
                        if k != 1 && w[o] > 0.02 {
                            stale += 1;
                        }
                    }
                }
                for (k, w) in amps.iter().enumerate() {
                    let c = classify(w, seg, expect_for(k));
                    if c == WinClass::Wrong
                        && arg(args, "--dump-wrong").is_some()
                        && dump_rows.len() < 24
                    {
                        dump_rows.push(Json::str(format!(
                            "seek {t} win t={:.3}s rel={rel_ms:.0}ms track {k} seg {seg} expect {:.3}: {}",
                            *pos as f64 / f64::from(RATE),
                            expect_for(k),
                            w.iter().map(|v| format!("{v:.3}")).collect::<Vec<_>>().join(" ")
                        )));
                    }
                    checked += 1;
                    match c {
                        WinClass::Correct => correct += 1,
                        WinClass::Silent | WinClass::Partial => {
                            silent += 1;
                            window_all_correct = false;
                        }
                        WinClass::Wrong => {
                            wrong += 1;
                            window_all_correct = false;
                        }
                    }
                    if rel_ms >= 500.0 && c != WinClass::Correct {
                        post_warm_bad += 1;
                    }
                    if rel_ms >= 200.0 && c != WinClass::Correct {
                        bad200 += 1;
                    }
                }
                if window_all_correct && first_correct_ms.is_none() {
                    first_correct_ms = Some(rel_ms);
                }
            }
            wrong_total += wrong;
            stale_total += stale;
            bad200_total += bad200;
            post_warm_bad_total += post_warm_bad;
            checked_total += checked;
            seek_rows.push(Json::obj([
                ("seek_target_s", Json::Num(t)),
                (
                    "expected_segment_at_target",
                    Json::UInt((t_frames / seg_frames) % 8),
                ),
                ("track_windows_checked", Json::UInt(checked)),
                ("correct", Json::UInt(correct)),
                ("silent_or_partial_warmup", Json::UInt(silent)),
                ("wrong_stale_or_shifted_or_level", Json::UInt(wrong)),
                ("bad_after_500ms", Json::UInt(post_warm_bad)),
                ("bad_after_200ms", Json::UInt(bad200)),
                (
                    "old_segment_at_seek",
                    old_seg.map_or(Json::Null, |o| Json::UInt(o as u64)),
                ),
                ("stale_old_segment_windows_within_1s", Json::UInt(stale)),
                (
                    "first_fully_correct_window_ms_after_target",
                    first_correct_ms.map_or(Json::Null, Json::Num),
                ),
            ]));
        }
    } else {
        // offset: 3.8 s of media from the start; windows entirely before the offset must be silent, windows 300 ms after it must show segment 0
        std::thread::sleep(Duration::from_millis(3800));
        let all = snapshot(&a);
        let mut rows = Vec::new();
        for k in 0..tracks.min(8) {
            let d = offsets.get(k).copied().unwrap_or(0.0);
            let d_frames = (d * f64::from(RATE)) as u64;
            let (mut early_bad, mut early_n, mut late_bad, mut late_n) = (0u64, 0u64, 0u64, 0u64);
            for (pos, amps) in &all {
                let w = &amps[k];
                if *pos + 4800 + 2400 <= d_frames {
                    early_n += 1;
                    if w.iter().any(|v| *v > 0.012) {
                        early_bad += 1;
                    }
                } else if *pos >= d_frames + 14_400 && *pos + 4800 <= 3 * u64::from(RATE) {
                    late_n += 1;
                    if classify(w, 0, level) != WinClass::Correct {
                        late_bad += 1;
                    }
                }
            }
            offset_failures += early_bad + late_bad;
            rows.push(Json::obj([
                ("logical_track", Json::UInt(k as u64)),
                ("container_offset_s", Json::Num(d)),
                ("windows_before_offset", Json::UInt(early_n)),
                ("windows_before_offset_not_silent", Json::UInt(early_bad)),
                ("windows_after_offset", Json::UInt(late_n)),
                ("windows_after_offset_not_correct", Json::UInt(late_bad)),
            ]));
        }
        offsets_json = Json::Arr(rows);
    }
    let first_ts: Vec<Json> = a
        .stats
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .first_ts
        .iter()
        .map(|v| v.map_or(Json::Null, |x| Json::Num(x as f64 / 1e7)))
        .collect();
    let audio = audio_stats_json(&a);
    a.close();
    Json::obj([
        ("file", Json::str(path)),
        ("tracks", Json::UInt(tracks as u64)),
        ("scenario", Json::str(scenario)),
        ("seeks", Json::Arr(seek_rows)),
        ("track_windows_checked_total", Json::UInt(checked_total)),
        ("wrong_windows_total", Json::UInt(wrong_total)),
        ("stale_old_segment_windows_total", Json::UInt(stale_total)),
        ("bad_windows_after_200ms_total", Json::UInt(bad200_total)),
        (
            "bad_windows_after_500ms_total",
            Json::UInt(post_warm_bad_total),
        ),
        ("dump", Json::Arr(dump_rows)),
        ("offset_rows", offsets_json),
        ("offset_failures_total", Json::UInt(offset_failures)),
        ("first_ts_after_last_seek_s", Json::Arr(first_ts)),
        ("audio", audio),
        (
            "thresholds",
            Json::str(
                "expected amplitude (--level, default 0.125 for the mono position-coded files) x gain (-20% / +30%); other candidate frequencies <= 0.02; silence <= 0.012",
            ),
        ),
    ])
}

fn kind_text(k: container::TrackKind) -> &'static str {
    match k {
        container::TrackKind::Video => "video",
        container::TrackKind::Audio => "audio",
        container::TrackKind::Other => "other",
    }
}

fn opt_f(v: Option<f64>) -> Json {
    v.map_or(Json::Null, Json::Num)
}

fn opt_s(v: &Option<String>) -> Json {
    v.as_ref().map_or(Json::Null, |s| Json::str(s.clone()))
}

/// Track identity, backend binding and frame timing of a file (Task 008, L-39): container metadata read by `container::read_container`
/// next to what the Media Foundation Source Reader reports, the verified mapping between them and the first time stamps of every stream.
fn tracks_cmd(path: &str, args: &[String]) -> Json {
    let info = match container::read_container(Path::new(path)) {
        Ok(i) => i,
        Err(e) => return Json::obj([("file", Json::str(path)), ("container_error", Json::str(e))]),
    };
    let backend = inspect(path).ok();
    let backend_audio: Vec<(u32, u32)> = backend.as_ref().map_or_else(Vec::new, |b| {
        b.streams
            .iter()
            .filter(|s| s.kind == playback_poc::media::Kind::Audio)
            .map(|s| s.audio)
            .collect()
    });
    let binding = container::bind_audio(&info, &backend_audio);
    let basis = match &binding.basis {
        container::BindingBasis::Properties => "properties".to_string(),
        container::BindingBasis::OrderRule => "order_rule_for_container_family".to_string(),
        container::BindingBasis::Unverified(r) => format!("UNVERIFIED: {r}"),
    };
    // real time stamps from the backend: first video frames
    let mut video_ts: Vec<i64> = Vec::new();
    if let Ok(mut v) = VideoSource::open(path, None) {
        let want = num(args, "--frames", 240.0) as usize;
        while video_ts.len() < want {
            match v.read_next() {
                Ok(Some(f)) => video_ts.push(f.ts),
                _ => break,
            }
        }
    }
    let deltas: Vec<f64> = video_ts
        .windows(2)
        .map(|w| (w[1] - w[0]) as f64 / 1e4)
        .collect();
    let (dmin, dmax) = (
        deltas.iter().copied().fold(f64::MAX, f64::min),
        deltas.iter().copied().fold(f64::MIN, f64::max),
    );
    let backend_avg = if video_ts.len() > 1 {
        (video_ts.len() - 1) as f64 * 1e7 / (video_ts[video_ts.len() - 1] - video_ts[0]) as f64
    } else {
        f64::NAN
    };
    let mf_fps = backend
        .as_ref()
        .and_then(|b| {
            b.streams
                .iter()
                .find(|s| s.kind == playback_poc::media::Kind::Video)
        })
        .map_or(f64::NAN, |s| f64::from(s.fps.0) / f64::from(s.fps.1.max(1)));
    // first audio time stamp of each backend ordinal
    let mut audio_first = Vec::new();
    for ord in 0..backend_audio.len() {
        let ts = AudioSource::open(path, ord, false)
            .ok()
            .and_then(|mut a| a.read_next().ok().flatten())
            .map(|b| b.ts as f64 / 1e7);
        audio_first.push(opt_f(ts));
    }
    let mut audio_k = 0usize;
    let rows: Vec<Json> = info
        .tracks
        .iter()
        .map(|t| {
            let logical = (t.kind == container::TrackKind::Audio).then(|| {
                let k = audio_k;
                audio_k += 1;
                k
            });
            Json::obj([
                ("container_order_index", Json::UInt(t.index as u64)),
                ("container_track_id", Json::UInt(t.id)),
                ("container_track_uid", t.uid.map_or(Json::Null, Json::UInt)),
                ("kind", Json::str(kind_text(t.kind))),
                ("codec", Json::str(t.codec.clone())),
                ("language", opt_s(&t.language)),
                ("name", opt_s(&t.name)),
                (
                    "logical_audio_track",
                    logical.map_or(Json::Null, |k| Json::UInt(k as u64)),
                ),
                (
                    "backend_audio_ordinal",
                    logical
                        .and_then(|k| binding.backend_ordinal.get(k).copied())
                        .map_or(Json::Null, |o| Json::UInt(o as u64)),
                ),
                (
                    "channels",
                    t.channels.map_or(Json::Null, |v| Json::UInt(u64::from(v))),
                ),
                (
                    "sample_rate",
                    t.sample_rate
                        .map_or(Json::Null, |v| Json::UInt(u64::from(v))),
                ),
                (
                    "size",
                    t.size
                        .map_or(Json::Null, |(w, h)| Json::str(format!("{w}x{h}"))),
                ),
                (
                    "sample_count",
                    t.sample_count.map_or(Json::Null, Json::UInt),
                ),
                ("duration_s", opt_f(t.duration_s)),
                ("start_offset_s", opt_f(t.start_offset_s)),
                ("first_edit_media_time_s", opt_f(t.first_edit_media_time_s)),
                ("nominal_fps_container", opt_f(t.nominal_fps)),
                ("average_fps_container", opt_f(t.average_fps)),
                (
                    "timing",
                    Json::str(match t.timing {
                        container::Timing::Cfr => "CFR",
                        container::Timing::Vfr => "VFR",
                        container::Timing::Unknown => "unknown",
                        container::Timing::NotVideo => "n/a",
                    }),
                ),
            ])
        })
        .collect();
    Json::obj([
        ("file", Json::str(path)),
        (
            "container",
            Json::str(match info.container {
                container::Container::Mp4 => "mp4",
                container::Container::Mkv => "mkv",
            }),
        ),
        ("tracks", Json::Arr(rows)),
        (
            "audio_binding",
            Json::obj([
                ("basis", Json::str(basis)),
                (
                    "backend_ordinal_of_container_audio_track",
                    Json::Arr(
                        binding
                            .backend_ordinal
                            .iter()
                            .map(|o| Json::UInt(*o as u64))
                            .collect(),
                    ),
                ),
            ]),
        ),
        (
            "backend_view",
            Json::obj([
                ("reported_video_fps", Json::Num(mf_fps)),
                ("observed_video_frames", Json::UInt(video_ts.len() as u64)),
                ("observed_average_fps", Json::Num(backend_avg)),
                ("observed_frame_delta_ms_min", Json::Num(dmin)),
                ("observed_frame_delta_ms_max", Json::Num(dmax)),
                (
                    "first_video_ts_s",
                    video_ts
                        .first()
                        .map_or(Json::Null, |t| Json::Num(*t as f64 / 1e7)),
                ),
                (
                    "first_audio_ts_s_by_backend_ordinal",
                    Json::Arr(audio_first),
                ),
            ]),
        ),
    ])
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let need = |i: usize| args.get(i).cloned().unwrap_or_else(|| usage());
    let j = match args.first().map(String::as_str) {
        Some("inventory") => inventory(),
        Some("info") => info(&need(1), &args),
        Some("play") => play(&need(1), &args),
        Some("seek-bench") => seek_bench(&need(1), &args),
        Some("seek-list") => seek_list(&need(1), &args),
        Some("first-frame") => first_frame(&need(1), &args),
        Some("resume-bench") => resume_bench(&need(1), &args),
        Some("switch") => switch(&need(1), &need(2), &args),
        Some("cycle") => cycle(&need(1), &args),
        Some("mix") => mix(&need(1), &args),
        Some("leak-probe") => leak_probe(&need(1), &args),
        Some("bad") => bad(&need(1)),
        Some("tones") => tones(&need(1)),
        Some("streams") => streams(&need(1)),
        Some("tracks") => tracks_cmd(&need(1), &args),
        Some("mixr") => mixr(&need(1), &args),
        _ => usage(),
    };
    emit(&j);
}

fn usage() -> ! {
    eprintln!(
        "usage: mf-play inventory | info F | play F | seek-bench F | first-frame F | resume-bench F | switch A B | cycle F | mix F --tracks N | bad DIR"
    );
    std::process::exit(64);
}
