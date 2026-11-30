//! DXGI Desktop Duplication of ONE monitor (only with the owner's separate consent; nothing is saved or sent).
//!
//! The D3D11 device is created on the adapter that owns the output (documented requirement). `AcquireNextFrame` always uses
//! a bounded timeout; `ReleaseFrame` is guaranteed by an RAII guard on every path; `DXGI_ERROR_ACCESS_LOST` re-creates the
//! duplication (bounded retries). Cursor-only updates are told apart from desktop-image updates through
//! `LastPresentTime == 0 && LastMouseUpdateTime != 0` (documented), so unique source frames, `AccumulatedFrames` and
//! `AcquireNextFrame` calls are counted separately.

#![allow(unsafe_code)] // thin FFI calls over the windows crate; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md)

use std::collections::HashSet;
use std::time::{Duration, Instant};

use mf_harness::json::Json;
use mf_harness::stats;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    IDXGIAdapter1, IDXGIFactory1, IDXGIOutput, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::core::Interface;

use crate::gpuinfo;
use crate::ids;

/// Desktop Duplication run configuration.
#[derive(Debug, Clone)]
pub struct DxgiConfig {
    /// Output device name, e.g. `\\.\DISPLAY1`.
    pub monitor: String,
    /// Duration in seconds (hard limit enforced by the loop).
    pub duration_s: f64,
    /// `AcquireNextFrame` timeout in ms (never INFINITE).
    pub timeout_ms: u32,
    /// Verify frame ids from the top-left strip of the monitor (diagnostic read-back of 320x8 pixels).
    pub verify_ids: bool,
    /// Simulate `ACCESS_LOST` once after this many desktop frames (exercises the recovery path; own code only).
    pub simulate_access_lost_after: Option<u64>,
    /// Optional per-frame CSV (`arrival_qpc,last_present_qpc,frame_id`).
    pub frame_log: Option<std::path::PathBuf>,
}

fn qpc() -> i64 {
    let mut v = 0i64;
    // SAFETY: `v` is a live local.
    let _ = unsafe { QueryPerformanceCounter(&mut v) };
    v
}

fn find_output(name: &str) -> Result<(IDXGIAdapter1, IDXGIOutput), String> {
    // SAFETY: plain factory creation.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.map_err(|e| e.to_string())?;
    let mut i = 0;
    // SAFETY: valid factory; the loop ends at DXGI_ERROR_NOT_FOUND.
    while let Ok(a) = unsafe { factory.EnumAdapters1(i) } {
        let mut o = 0;
        // SAFETY: valid adapter; the loop ends at DXGI_ERROR_NOT_FOUND.
        while let Ok(out) = unsafe { a.EnumOutputs(o) } {
            // SAFETY: valid output.
            if let Ok(d) = unsafe { out.GetDesc() } {
                let dn = String::from_utf16_lossy(&d.DeviceName);
                if dn.trim_end_matches('\0').eq_ignore_ascii_case(name) {
                    return Ok((a, out));
                }
            }
            o += 1;
        }
        i += 1;
    }
    Err(format!("output {name} not found on any adapter"))
}

fn duplicate(out: &IDXGIOutput, device: &ID3D11Device) -> Result<IDXGIOutputDuplication, String> {
    let o1: IDXGIOutput1 = out.cast().map_err(|e| e.to_string())?;
    // SAFETY: valid output and a device created from the adapter that owns the output (checked by the caller).
    unsafe { o1.DuplicateOutput(device) }.map_err(|e| format!("DuplicateOutput: {e}"))
}

/// Guarantees `ReleaseFrame` on every path after a successful `AcquireNextFrame`.
struct FrameGuard<'a>(&'a IDXGIOutputDuplication);

impl Drop for FrameGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: the guard exists only after a successful AcquireNextFrame on this duplication.
        let _ = unsafe { self.0.ReleaseFrame() };
    }
}

fn pct(v: &mut [f64]) -> Json {
    v.sort_by(f64::total_cmp);
    match (
        stats::percentile_sorted(v, 50.0),
        stats::percentile_sorted(v, 95.0),
        stats::percentile_sorted(v, 99.0),
    ) {
        (Some(a), Some(b), Some(c)) => Json::obj([
            ("n", Json::UInt(v.len() as u64)),
            ("p50", Json::Num(a)),
            ("p95", Json::Num(b)),
            ("p99", Json::Num(c)),
        ]),
        _ => Json::Null,
    }
}

/// Runs a bounded duplication session and returns its report.
pub fn run(cfg: &DxgiConfig) -> Result<Json, String> {
    let (adapter, output) = find_output(&cfg.monitor)?;
    // SAFETY: valid adapter.
    let adesc = unsafe { adapter.GetDesc1() }.map_err(|e| e.to_string())?;
    let (device, ctx, level): (ID3D11Device, ID3D11DeviceContext, String) =
        gpuinfo::create_device(Some(&adapter))
            .map_err(|e| format!("D3D11 device on the output's adapter: {e}"))?;
    // `Option` because the old duplication MUST be released before a new one is created for the same output:
    // DuplicateOutput fails with E_INVALIDARG otherwise (found in A12, first attempt; it also affected the real ACCESS_LOST path).
    let mut dup_slot: Option<windows::Win32::Graphics::Dxgi::IDXGIOutputDuplication> =
        Some(duplicate(&output, &device)?);
    let mut freq = 0i64;
    // SAFETY: `freq` is a live local.
    let _ = unsafe { QueryPerformanceFrequency(&mut freq) };
    let staging = if cfg.verify_ids {
        let d = D3D11_TEXTURE2D_DESC {
            Width: ids::STRIP_W as u32,
            Height: ids::STRIP_H as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut t: Option<ID3D11Texture2D> = None;
        // SAFETY: valid device; locals.
        unsafe { device.CreateTexture2D(&d, None, Some(&mut t)) }.map_err(|e| e.to_string())?;
        t
    } else {
        None
    };

    let (
        mut calls,
        mut timeouts,
        mut desktop_updates,
        mut cursor_only,
        mut accumulated,
        mut access_lost,
        mut simulated_lost,
        mut protected_masked,
        mut rects_coalesced,
    ) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    let mut ids_seen: Vec<Option<u32>> = Vec::new();
    let mut last_present: Vec<i64> = Vec::new();
    let mut arrivals: Vec<i64> = Vec::new();
    let mut recreate_ms: Vec<f64> = Vec::new();
    let mut sim_done = false;
    let t0 = Instant::now();
    let start_qpc = qpc();
    while t0.elapsed() < Duration::from_secs_f64(cfg.duration_s) {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut res: Option<IDXGIResource> = None;
        calls += 1;
        let Some(dup) = dup_slot.as_ref() else {
            return Err("internal error: no duplication object".into());
        };
        // SAFETY: valid duplication; `info`/`res` are live locals; the timeout is finite.
        let r = unsafe { dup.AcquireNextFrame(cfg.timeout_ms, &mut info, &mut res) };
        match r {
            Ok(()) => {
                let _guard = FrameGuard(dup);
                let now = qpc();
                if info.LastPresentTime != 0 {
                    desktop_updates += 1;
                    accumulated += u64::from(info.AccumulatedFrames);
                    arrivals.push(now);
                    last_present.push(info.LastPresentTime);
                    if info.ProtectedContentMaskedOut.as_bool() {
                        protected_masked += 1;
                    }
                    if info.RectsCoalesced.as_bool() {
                        rects_coalesced += 1;
                    }
                    let mut id = None;
                    if let (Some(stg), Some(res)) = (staging.as_ref(), res.as_ref())
                        && let Ok(tex) = res.cast::<ID3D11Texture2D>()
                    {
                        let bx = D3D11_BOX {
                            left: 0,
                            top: 0,
                            front: 0,
                            right: ids::STRIP_W as u32,
                            bottom: ids::STRIP_H as u32,
                            back: 1,
                        };
                        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                        // SAFETY: valid context/textures; the box lies inside the (monitor-sized) texture; Map/Unmap paired.
                        unsafe {
                            ctx.CopySubresourceRegion(stg, 0, 0, 0, 0, &tex, 0, Some(&bx));
                            if ctx.Map(stg, 0, D3D11_MAP_READ, 0, Some(&mut m)).is_ok() {
                                let len =
                                    m.RowPitch as usize * (ids::STRIP_H - 1) + ids::STRIP_W * 4;
                                id = ids::decode_bgra(
                                    std::slice::from_raw_parts(m.pData.cast::<u8>(), len),
                                    m.RowPitch as usize,
                                );
                                ctx.Unmap(stg, 0);
                            }
                        }
                    }
                    ids_seen.push(id);
                } else if info.LastMouseUpdateTime != 0 {
                    cursor_only += 1;
                }
            }
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => timeouts += 1,
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                access_lost += 1;
                let r0 = Instant::now();
                drop(res);
                drop(dup_slot.take()); // release the lost duplication first
                let mut ok = false;
                for _ in 0..5 {
                    std::thread::sleep(Duration::from_millis(100));
                    if let Ok(d) = duplicate(&output, &device) {
                        dup_slot = Some(d);
                        ok = true;
                        break;
                    }
                }
                recreate_ms.push(r0.elapsed().as_secs_f64() * 1000.0);
                if !ok {
                    return Err("DXGI_ERROR_ACCESS_LOST and the duplication could not be re-created in 5 attempts".into());
                }
            }
            Err(e) => return Err(format!("AcquireNextFrame: {e}")),
        }
        if let Some(n) = cfg.simulate_access_lost_after
            && !sim_done
            && desktop_updates >= n
        {
            sim_done = true;
            simulated_lost += 1;
            let r0 = Instant::now();
            // same recovery path as for a real ACCESS_LOST: release the old duplication, then create a new one
            drop(dup_slot.take());
            match duplicate(&output, &device) {
                Ok(d) => dup_slot = Some(d),
                Err(e) => return Err(format!("simulated ACCESS_LOST recovery failed: {e}")),
            }
            recreate_ms.push(r0.elapsed().as_secs_f64() * 1000.0);
        }
    }
    let stop_qpc = qpc();
    if let Some(p) = &cfg.frame_log {
        let mut csv = String::from("arrival_qpc,last_present_qpc,frame_id\n");
        for ((a, l), id) in arrivals.iter().zip(&last_present).zip(&ids_seen) {
            csv.push_str(&format!(
                "{a},{l},{}\n",
                id.map_or("NA".into(), |v| v.to_string())
            ));
        }
        std::fs::write(p, csv).map_err(|e| e.to_string())?;
    }
    let decoded: Vec<u32> = ids_seen.iter().flatten().copied().collect();
    let unique: HashSet<u32> = decoded.iter().copied().collect();
    let mut arr_int: Vec<f64> = arrivals
        .windows(2)
        .map(|w| (w[1] - w[0]) as f64 * 1000.0 / freq as f64)
        .collect();
    let measured_s = (stop_qpc - start_qpc) as f64 / freq as f64;
    Ok(Json::obj([
        ("method", Json::str("DXGI_DesktopDuplication")),
        ("monitor", Json::str(cfg.monitor.clone())),
        (
            "output_adapter_luid",
            Json::str(gpuinfo::luid_text(adesc.AdapterLuid)),
        ),
        (
            "output_adapter_name",
            Json::str(String::from_utf16_lossy(&adesc.Description).trim_end_matches('\0')),
        ),
        ("d3d_feature_level", Json::str(level)),
        ("start_qpc", Json::Num(start_qpc as f64)),
        ("stop_qpc", Json::Num(stop_qpc as f64)),
        ("qpc_freq", Json::Num(freq as f64)),
        ("measured_s", Json::Num(measured_s)),
        ("acquirenextframe_calls", Json::UInt(calls)),
        ("wait_timeouts", Json::UInt(timeouts)),
        ("desktop_image_updates", Json::UInt(desktop_updates)),
        ("cursor_only_updates", Json::UInt(cursor_only)),
        ("accumulated_frames_sum", Json::UInt(accumulated)),
        (
            "protected_content_masked_frames",
            Json::UInt(protected_masked),
        ),
        ("rects_coalesced_frames", Json::UInt(rects_coalesced)),
        ("access_lost_real", Json::UInt(access_lost)),
        (
            "access_lost_simulated_recoveries",
            Json::UInt(simulated_lost),
        ),
        ("recreate_ms", pct(&mut recreate_ms)),
        ("ids_decoded", Json::UInt(decoded.len() as u64)),
        ("ids_unique", Json::UInt(unique.len() as u64)),
        (
            "duplicate_ids",
            Json::UInt((decoded.len() - unique.len()) as u64),
        ),
        (
            "mean_desktop_updates_per_s",
            Json::Num(desktop_updates as f64 / measured_s.max(1e-9)),
        ),
        ("arrival_interval_ms", pct(&mut arr_int)),
        (
            "note",
            Json::str(
                "AccumulatedFrames, AcquireNextFrame calls and unique source frames are NOT equivalent; cursor-only updates are excluded from desktop updates",
            ),
        ),
    ]))
}
