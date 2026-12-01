//! `mf-encode` — hardware-encoder inventory and the deterministic encoder feed (Task 006, P01-D; EXPERIMENTAL).
//!
//! Commands:
//!   inventory [--out F]
//!   feed --scene simple|dynamic --codec h264|hevc --rc cqp:23|vbr:MEAN:MAX|cbr:BPS [--frames N --fps 60 --w 1920 --h 1080
//!        --adapter-luid L (render + encode adapter) --gop N --bframes N --label NAME --out-dir D --dump-frames i,j,k
//!        --pace max|realtime --max-bytes N --out F]
//! `feed` renders the deterministic scene on the GPU, converts BGRA -> NV12 on the GPU and encodes with a HARDWARE MFT; the
//! integrated WGC pipeline (worker) uses the same modules. Output: `<label>.h264|.h265` (Annex B), `<label>.pts.csv`, `<label>.json`.
//! Exit codes: 0 ok · 2 failure (message on stderr) · 64 usage.

#![allow(unsafe_code)] // only the D3D11 texture creation of the render target; SAFETY comment below

use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use capture_poc::mfenc::{
    Codec, EncoderConfig, MfEncoder, Packet, RateControl, SizeGate, list_hardware, max_window_bps,
};
use capture_poc::nv12::{COLOR_DESCRIPTION, Nv12Converter, readback_nv12};
use capture_poc::scene::{Scene, SceneRenderer, scene_time};
use capture_poc::{gpuinfo, probe};
use mf_harness::json::Json;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11RenderTargetView,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn fail(msg: &str) -> ! {
    eprintln!("mf-encode: {msg}");
    std::process::exit(2);
}

fn emit(out: Option<String>, j: &Json) {
    let text = j.pretty();
    match out {
        Some(p) => {
            if let Err(e) = std::fs::write(&p, &text) {
                fail(&format!("cannot write {p}: {e}"));
            }
        }
        None => print!("{text}"),
    }
}

fn parse_luid(t: &str) -> Option<(i32, u32)> {
    // "0x00000000_0x0001159D"
    let (h, l) = t.split_once('_')?;
    let h = u32::from_str_radix(h.trim_start_matches("0x"), 16).ok()?;
    let l = u32::from_str_radix(l.trim_start_matches("0x"), 16).ok()?;
    Some((h as i32, l))
}

fn inventory() -> Json {
    let adapters = gpuinfo::enumerate().unwrap_or_default();
    let mut ad = Vec::new();
    for a in &adapters {
        let luid = parse_luid(&a.luid);
        let mut per = Vec::new();
        for codec in [Codec::H264, Codec::Hevc] {
            let l = list_hardware(codec, luid);
            per.push(Json::obj([
                ("codec", Json::str(codec.name())),
                (
                    "hardware_encoder_mfts",
                    match &l {
                        Ok(v) => Json::Arr(
                            v.iter()
                                .map(|m| {
                                    Json::obj([
                                        ("name", Json::str(m.name.clone())),
                                        ("vendor", Json::str(m.vendor.clone())),
                                    ])
                                })
                                .collect(),
                        ),
                        Err(e) => Json::str(format!("ERROR {e}")),
                    },
                ),
            ]));
        }
        ad.push(Json::obj([
            ("name", Json::str(a.name.clone())),
            ("luid", Json::str(a.luid.clone())),
            ("vendor_id", Json::str(format!("0x{:04X}", a.vendor_id))),
            ("software_adapter", Json::Bool(a.software)),
            ("mft_enumeration_restricted_to_this_adapter", Json::Arr(per)),
        ]));
    }
    let any = |codec: Codec| match list_hardware(codec, None) {
        Ok(v) => Json::Arr(v.iter().map(|m| Json::str(m.name.clone())).collect()),
        Err(e) => Json::str(format!("ERROR {e}")),
    };
    let nv = match probe::nvenc_max_api_version() {
        Ok((a, b)) => Json::str(format!("NVENC API {a}.{b} supported by the driver")),
        Err(e) => Json::str(format!("UNAVAILABLE: {e}")),
    };
    let amf = match probe::amf_runtime_version() {
        Ok((a, b, c, d)) => Json::str(format!("AMF runtime {a}.{b}.{c}.{d}")),
        Err(e) => Json::str(format!("UNAVAILABLE: {e}")),
    };
    Json::obj([
        (
            "note_enumeration",
            Json::str(
                "MFTEnum2 with MFT_ENUM_ADAPTER_LUID does NOT filter by adapter on these drivers: every adapter lists the same MFTs; the encoder is selected by the MFT hardware vendor id (VEN_10DE / VEN_1002) of the adapter that owns the textures",
            ),
        ),
        (
            "note",
            Json::str(
                "levels: declared / detected by API / initialised / encoding / V4 engine activity: this command reports only 'detected by API' (version query + hardware MFT enumeration); initialisation and encoding are separate scenarios",
            ),
        ),
        ("nvenc_runtime", nv),
        ("amf_runtime", amf),
        (
            "av1",
            Json::str("recognition only: no AV1 encoder is created or forced"),
        ),
        ("hardware_encoder_mfts_any_adapter_h264", any(Codec::H264)),
        ("hardware_encoder_mfts_any_adapter_hevc", any(Codec::Hevc)),
        ("adapters", Json::Arr(ad)),
    ])
}

struct Sink {
    stream: std::io::BufWriter<std::fs::File>,
    sidecar: std::io::BufWriter<std::fs::File>,
    meta: Vec<(i64, usize)>,
    gate: SizeGate,
    index: u64,
}

impl Sink {
    fn push(&mut self, pk: Vec<Packet>) {
        for p in pk {
            if !self.gate.admit(p.data.len()) {
                continue; // HARD limit: the whole packet is refused and the gate stays closed
            }
            let _ = self.stream.write_all(&p.data);
            let _ = writeln!(
                self.sidecar,
                "{},{},{},{},{}",
                self.index,
                p.pts_100ns,
                p.dur_100ns,
                u8::from(p.key),
                p.data.len()
            );
            self.meta.push((p.pts_100ns, p.data.len()));
            self.index += 1;
        }
    }
}

fn feed(args: &[String]) {
    let scene = arg(args, "--scene")
        .and_then(|s| Scene::parse(&s))
        .unwrap_or_else(|| fail("--scene simple|dynamic required"));
    let codec = arg(args, "--codec")
        .and_then(|s| Codec::parse(&s))
        .unwrap_or_else(|| fail("--codec h264|hevc required"));
    let rc = arg(args, "--rc")
        .and_then(|s| RateControl::parse(&s))
        .unwrap_or_else(|| fail("--rc cqp:Q|vbr:MEAN:MAX|cbr:BPS required"));
    let num = |n: &str, d: f64| {
        arg(args, n)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(d)
    };
    let (w, h) = (num("--w", 1920.0) as u32, num("--h", 1080.0) as u32);
    let fps = num("--fps", 60.0) as u32;
    let frames = num("--frames", 14_400.0) as u64;
    let gop = num("--gop", 120.0) as u32;
    let b_frames = num("--bframes", 0.0) as u32;
    let max_bytes = num("--max-bytes", 3.0 * 1024.0 * 1024.0 * 1024.0) as u64;
    let label = arg(args, "--label").unwrap_or_else(|| "feed".into());
    let dir =
        PathBuf::from(arg(args, "--out-dir").unwrap_or_else(|| "perf-results/task006/feed".into()));
    let realtime = arg(args, "--pace").is_some_and(|p| p == "realtime");
    let dump: Vec<u64> = arg(args, "--dump-frames")
        .map(|s| s.split(',').filter_map(|v| v.parse().ok()).collect())
        .unwrap_or_default();
    if frames == 0 || frames > 60 * 60 * 20 * 60 {
        fail("--frames must be 1..=4320000 (20 min at 60 fps)");
    }
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| fail(&format!("out dir: {e}")));
    let luid_text = arg(args, "--adapter-luid");
    let luid = luid_text.as_deref().and_then(parse_luid);
    let adapter = gpuinfo::find_adapter(luid_text.as_deref())
        .unwrap_or_else(|e| fail(&format!("adapter: {e}")));
    // SAFETY: valid adapter.
    let adesc = unsafe { adapter.GetDesc1() }.unwrap_or_else(|e| fail(&e.to_string()));
    let (device, ctx, _) = gpuinfo::create_device(Some(&adapter))
        .unwrap_or_else(|e| fail(&format!("D3D11 device: {e}")));
    let renderer = SceneRenderer::new(&device).unwrap_or_else(|e| fail(&e));
    let conv = Nv12Converter::new(&device, &ctx, w, h, (fps, 1)).unwrap_or_else(|e| fail(&e));
    // render target (BGRA)
    let rt_desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        ..Default::default()
    };
    let mut rt = None;
    // SAFETY: valid device and descriptor; `rt` is a live local.
    unsafe { device.CreateTexture2D(&rt_desc, None, Some(&mut rt)) }
        .unwrap_or_else(|e| fail(&format!("render target: {e}")));
    let rt = rt.unwrap_or_else(|| fail("no render target"));
    let mut rtv: Option<ID3D11RenderTargetView> = None;
    // SAFETY: valid device and texture; `rtv` is a live local.
    unsafe { device.CreateRenderTargetView(&rt, None, Some(&mut rtv)) }
        .unwrap_or_else(|e| fail(&format!("RTV: {e}")));
    let rtv = rtv.unwrap_or_else(|| fail("no RTV"));
    const RING: usize = 8;
    let ring: Vec<_> = (0..RING)
        .map(|_| conv.create_nv12_texture().unwrap_or_else(|e| fail(&e)))
        .collect();

    let cfg = EncoderConfig {
        codec,
        width: w,
        height: h,
        fps: (fps, 1),
        rc,
        gop,
        b_frames,
        luid,
        vendor_id: Some(adesc.VendorId),
        low_latency: arg(args, "--low-latency").map_or_else(
            || capture_poc::mfenc::default_low_latency(adesc.VendorId),
            |v| v != "0",
        ),
    };
    let t_init = Instant::now();
    let mut enc = MfEncoder::new(&device, &cfg)
        .unwrap_or_else(|e| fail(&format!("encoder initialisation: {e}")));
    let init_ms = t_init.elapsed().as_secs_f64() * 1e3;

    let ext = if codec == Codec::H264 { "h264" } else { "h265" };
    let stream_path = dir.join(format!("{label}.{ext}"));
    let mut sink = Sink {
        stream: std::io::BufWriter::with_capacity(
            1 << 20,
            std::fs::File::create(&stream_path)
                .unwrap_or_else(|e| fail(&format!("stream file: {e}"))),
        ),
        sidecar: std::io::BufWriter::new(
            std::fs::File::create(dir.join(format!("{label}.pts.csv")))
                .unwrap_or_else(|e| fail(&format!("sidecar: {e}"))),
        ),
        meta: Vec::new(),
        gate: SizeGate::new(max_bytes),
        index: 0,
    };
    let _ = writeln!(sink.sidecar, "index,pts_100ns,dur_100ns,key,bytes");
    let mut stopped_by_limit = false;
    // TEST HOOK (Task 007, timeline scenario): every K-th frame is not submitted, so its slot stays a gap in the PTS timeline
    let skip_every = num("--skip-every", 0.0) as u64;
    let mut skipped_by_hook = 0u64;
    let dur_100ns = (10_000_000u64 / u64::from(fps)) as i64;
    let mut dumped = Vec::new();
    let (mut render_us, mut convert_us) = (0u64, 0u64);
    let t_run = Instant::now();
    for f in 0..frames {
        if skip_every > 0 && f % skip_every == skip_every - 1 {
            skipped_by_hook += 1;
            continue;
        }
        if realtime {
            let due = Duration::from_secs_f64(f as f64 / f64::from(fps));
            if let Some(w) = due.checked_sub(t_run.elapsed()) {
                std::thread::sleep(w);
            }
        }
        // bounded in-flight: never overwrite a ring slot the encoder may still read
        let guard = Instant::now();
        while enc.in_flight() >= (RING as u64 - 1) {
            if let Err(e) = enc.pump() {
                fail(&format!("encoder: {e}"));
            }
            sink.push(enc.take_packets());
            if guard.elapsed() > Duration::from_secs(10) {
                fail("encoder did not return packets for 10 s (stalled)");
            }
            std::thread::sleep(Duration::from_micros(300));
        }
        let t0 = Instant::now();
        renderer.render(
            &ctx,
            &rtv,
            w,
            h,
            scene,
            scene_time(scene, f, f64::from(fps)),
        );
        render_us += t0.elapsed().as_micros() as u64;
        let t1 = Instant::now();
        let slot = &ring[(f as usize) % RING];
        if let Err(e) = conv.convert(&rt, slot) {
            fail(&format!("conversion: {e}"));
        }
        convert_us += t1.elapsed().as_micros() as u64;
        if dump.contains(&f) {
            match readback_nv12(&device, &ctx, slot, w, h) {
                Ok(b) => {
                    let p = dir.join(format!("{label}.ref-{f}.nv12"));
                    if std::fs::write(&p, &b).is_ok() {
                        dumped.push(Json::UInt(f));
                    }
                }
                Err(e) => fail(&format!("reference dump: {e}")),
            }
        }
        let pts = (f as i128 * 10_000_000i128 / i128::from(fps)) as i64;
        match enc.submit(slot, pts, dur_100ns, Duration::from_secs(5)) {
            Ok(true) => {}
            Ok(false) => fail("encoder refused input for 5 s"),
            Err(e) => fail(&format!("encoder: {e}")),
        }
        sink.push(enc.take_packets());
        if sink.gate.is_closed() {
            stopped_by_limit = true;
            break;
        }
    }
    let loop_s = t_run.elapsed().as_secs_f64();
    if let Err(e) = enc.drain(Duration::from_secs(20)) {
        fail(&format!("drain: {e}"));
    }
    sink.push(enc.take_packets());
    let total_s = t_run.elapsed().as_secs_f64();
    let _ = sink.stream.flush();
    let _ = sink.sidecar.flush();
    stopped_by_limit |= sink.gate.is_closed();
    let (written, pk_meta) = (sink.gate.written(), std::mem::take(&mut sink.meta));
    let submitted = enc.stats.inputs;
    let video_s = submitted as f64 / f64::from(fps);
    let avg_bps = if video_s > 0.0 {
        written as f64 * 8.0 / video_s
    } else {
        0.0
    };
    let win_bps = max_window_bps(&pk_meta, 10_000_000);
    let win5_bps = max_window_bps(&pk_meta, 50_000_000);
    let st = &enc.stats;
    let report = Json::obj([
        ("label", Json::str(label.clone())),
        ("scene", Json::str(scene.name())),
        ("codec", Json::str(codec.name())),
        ("mft", Json::str(enc.mft_name.clone())),
        (
            "adapter_name",
            Json::str(String::from_utf16_lossy(&adesc.Description).trim_end_matches('\0')),
        ),
        (
            "adapter_luid",
            Json::str(gpuinfo::luid_text(adesc.AdapterLuid)),
        ),
        ("rate_control_request", Json::str(format!("{rc:?}"))),
        (
            "rate_control_applied_by_driver",
            Json::Obj(
                enc.applied
                    .iter()
                    .map(|(k, v)| (k.clone(), Json::str(v.clone())))
                    .collect(),
            ),
        ),
        ("gop_requested", Json::UInt(u64::from(gop))),
        ("b_frames_requested", Json::UInt(u64::from(b_frames))),
        ("frame_size", Json::str(format!("{w}x{h}"))),
        ("fps", Json::UInt(u64::from(fps))),
        ("color", Json::str(COLOR_DESCRIPTION)),
        ("frames_requested", Json::UInt(frames)),
        ("frames_submitted", Json::UInt(submitted)),
        ("packets", Json::UInt(st.outputs)),
        ("key_frames", Json::UInt(st.keys)),
        ("stopped_by_size_limit", Json::Bool(stopped_by_limit)),
        ("max_bytes_limit", Json::UInt(max_bytes)),
        (
            "packets_discarded_by_size_limit",
            Json::UInt(sink.gate.discarded_packets),
        ),
        (
            "bytes_discarded_by_size_limit",
            Json::UInt(sink.gate.discarded_bytes),
        ),
        ("packets_written", Json::UInt(sink.index)),
        ("frames_skipped_by_test_hook", Json::UInt(skipped_by_hook)),
        ("stream_bytes", Json::UInt(written)),
        ("stream_mib", Json::Num(written as f64 / 1_048_576.0)),
        ("stream_mb", Json::Num(written as f64 / 1_000_000.0)),
        ("video_seconds", Json::Num(video_s)),
        ("average_bitrate_bps", Json::Num(avg_bps)),
        ("max_bitrate_1s_window_bps", Json::Num(win_bps)),
        ("max_bitrate_5s_window_bps", Json::Num(win5_bps)),
        ("bitrate_window_s", Json::Num(1.0)),
        ("encode_loop_wall_s", Json::Num(loop_s)),
        ("total_wall_s_incl_drain", Json::Num(total_s)),
        (
            "encode_speed_x_realtime",
            Json::Num(video_s / total_s.max(1e-9)),
        ),
        ("init_ms", Json::Num(init_ms)),
        (
            "render_cpu_submit_us_mean",
            Json::Num(render_us as f64 / frames.max(1) as f64),
        ),
        (
            "convert_cpu_submit_us_mean",
            Json::Num(convert_us as f64 / frames.max(1) as f64),
        ),
        (
            "process_input_us_mean",
            Json::Num(st.input_us as f64 / submitted.max(1) as f64),
        ),
        (
            "wait_for_need_input_us_mean",
            Json::Num(st.wait_us as f64 / submitted.max(1) as f64),
        ),
        ("refused_inputs", Json::UInt(st.refused)),
        ("max_frames_in_flight", Json::UInt(st.max_in_flight)),
        ("ring_textures", Json::UInt(RING as u64)),
        ("reference_frames_dumped", Json::Arr(dumped)),
        ("stream_file", Json::str(stream_path.to_string_lossy())),
    ]);
    emit(arg(args, "--out"), &report);
}

pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("inventory") => emit(arg(&args, "--out"), &inventory()),
        Some("feed") => feed(&args),
        _ => {
            eprintln!("usage: mf-encode inventory|feed ...");
            std::process::exit(64);
        }
    }
}
