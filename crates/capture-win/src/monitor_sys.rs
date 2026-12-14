//! The display topology of this desktop, METADATA ONLY (Task 036, Phase 06-H, ADR 0068): the active CCD paths with their source modes and the names of
//! their sources and targets (`QueryDisplayConfig`, `DisplayConfigGetDeviceInfo`), and the HMONITOR list of the desktop (`EnumDisplayMonitors` with no
//! device context, `GetMonitorInfoW`, `GetDpiForMonitor`). Nothing here reads a picture: no device context, no bitmap, no capture item, no DXGI output.
//!
//! Bounded: at most [`MAX_PATHS`] paths and [`MAX_MODES`] modes (fixed buffers, no growing retry), at most [`MAX_HMONITORS`] monitors. The topology is read
//! as CCD -> HMONITORs -> CCD; when the two CCD readings differ, the reading is repeated (at most [`ATTEMPTS`] times) and then reported as a problem.
//! The device path and EDID ids are returned to `monitor_list`, which only hashes them; nothing is printed here.
#![allow(unsafe_code)] // thin FFI calls over windows-sys; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md)

use crate::monitor_list::{RawGdiMonitor, RawSource, RawTarget, RawTopology};
use windows_sys::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    DisplayConfigGetDeviceInfo, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LPARAM, LUID, RECT,
};
use windows_sys::Win32::Graphics::Gdi::{
    DISPLAYCONFIG_PATH_ACTIVE, DISPLAYCONFIG_PATH_MODE_IDX_INVALID, EnumDisplayMonitors,
    GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

pub const MAX_PATHS: usize = 64;
pub const MAX_MODES: usize = 128;
pub const MAX_HMONITORS: usize = 64;
pub const ATTEMPTS: usize = 3;

fn luid(l: LUID) -> u64 {
    (u64::from(l.HighPart as u32) << 32) | u64::from(l.LowPart)
}

fn wide(s: &[u16]) -> String {
    let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..n])
}

/// One reading of the topology (see the module documentation).
pub fn read_topology() -> RawTopology {
    for _ in 0..ATTEMPTS {
        let first = ccd();
        let monitors = gdi_monitors();
        let second = ccd();
        match (first, second) {
            (Ok(a), Ok(b)) if a == b => {
                return RawTopology {
                    sources: a,
                    monitors,
                    problem: None,
                };
            }
            (Ok(_), Ok(_)) => {} // changed while it was read: once more
            (Err(e), _) | (_, Err(e)) => {
                return RawTopology {
                    sources: Vec::new(),
                    monitors,
                    problem: Some(e),
                };
            }
        }
    }
    RawTopology {
        sources: Vec::new(),
        monitors: gdi_monitors(),
        problem: Some(crate::reasons::TOPOLOGY_CHANGING.into()),
    }
}

/// The active CCD paths grouped by source.
fn ccd() -> Result<Vec<RawSource>, String> {
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); MAX_PATHS];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); MAX_MODES];
    let mut np = MAX_PATHS as u32;
    let mut nm = MAX_MODES as u32;
    // SAFETY: the counts name the real lengths of the two live buffers; the topology id is optional (null) with QDC_ONLY_ACTIVE_PATHS (documented).
    let r = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            std::ptr::null_mut(),
        )
    };
    if r == ERROR_INSUFFICIENT_BUFFER {
        return Err(crate::reasons::with_detail(
            crate::reasons::TOO_MANY_PATHS,
            MAX_PATHS,
        ));
    }
    if r != ERROR_SUCCESS {
        return Err(crate::reasons::with_detail(
            crate::reasons::TOPOLOGY_READ_FAILED,
            r,
        ));
    }
    paths.truncate((np as usize).min(MAX_PATHS));
    modes.truncate((nm as usize).min(MAX_MODES));
    let mut out: Vec<RawSource> = Vec::new();
    for p in paths
        .iter()
        .filter(|p| p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0)
    {
        let s_luid = luid(p.sourceInfo.adapterId);
        let s_id = p.sourceInfo.id;
        let target = target_of(p);
        if let Some(s) = out
            .iter_mut()
            .find(|s| s.adapter_luid == s_luid && s.id == s_id)
        {
            s.targets.push(target);
            continue;
        }
        // SAFETY: without QDC_VIRTUAL_MODE_AWARE the union holds `modeInfoIdx` (documented); it is checked against the buffer before use.
        let idx = unsafe { p.sourceInfo.Anonymous.modeInfoIdx };
        let (mut width, mut height, mut x, mut y) = (0, 0, 0, 0);
        if idx != DISPLAYCONFIG_PATH_MODE_IDX_INVALID
            && let Some(m) = modes.get(idx as usize)
            && m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
            && luid(m.adapterId) == s_luid
            && m.id == s_id
        {
            // SAFETY: `infoType` says the union holds a source mode.
            let sm = unsafe { m.Anonymous.sourceMode };
            (width, height, x, y) = (sm.width, sm.height, sm.position.x, sm.position.y);
        }
        let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
        name.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
        name.header.adapterId = p.sourceInfo.adapterId;
        name.header.id = s_id;
        // SAFETY: the pointer is derived from the WHOLE live struct (the call writes all of it); the header at its start names its size and type.
        let ok = unsafe {
            DisplayConfigGetDeviceInfo(
                (&mut name as *mut DISPLAYCONFIG_SOURCE_DEVICE_NAME)
                    .cast::<DISPLAYCONFIG_DEVICE_INFO_HEADER>(),
            )
        } == 0;
        out.push(RawSource {
            adapter_luid: s_luid,
            id: s_id,
            gdi_name: if ok {
                wide(&name.viewGdiDeviceName)
            } else {
                String::new()
            },
            width,
            height,
            x,
            y,
            targets: vec![target],
        });
        if out.len() >= MAX_PATHS {
            break;
        }
    }
    Ok(out)
}

fn target_of(p: &DISPLAYCONFIG_PATH_INFO) -> RawTarget {
    let t = &p.targetInfo;
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
    name.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
    name.header.adapterId = t.adapterId;
    name.header.id = t.id;
    // SAFETY: the pointer is derived from the WHOLE live struct (the call writes all of it); the header at its start names its size and type.
    let ok = unsafe {
        DisplayConfigGetDeviceInfo(
            (&mut name as *mut DISPLAYCONFIG_TARGET_DEVICE_NAME)
                .cast::<DISPLAYCONFIG_DEVICE_INFO_HEADER>(),
        )
    } == 0;
    // SAFETY: both union members are a plain u32.
    let flags = unsafe { name.flags.Anonymous.value };
    RawTarget {
        adapter_luid: luid(t.adapterId),
        id: t.id,
        available: t.targetAvailable != 0,
        technology: t.outputTechnology,
        rotation: t.rotation,
        refresh: (t.refreshRate.Numerator, t.refreshRate.Denominator),
        friendly: if ok {
            wide(&name.monitorFriendlyDeviceName)
        } else {
            String::new()
        },
        device_path: if ok {
            wide(&name.monitorDevicePath)
        } else {
            String::new()
        },
        // edidIdsValid = bit 2 of the flags
        edid: (ok && flags & 0b100 != 0)
            .then_some((name.edidManufactureId, name.edidProductCodeId)),
        connector: if ok { name.connectorInstance } else { 0 },
    }
}

// SAFETY: the enumeration callback; only `gdi_monitors` passes it to `EnumDisplayMonitors`, always with `data` = the address of a live `Vec<HMONITOR>`.
unsafe extern "system" fn collect(h: HMONITOR, _dc: HDC, _r: *mut RECT, data: LPARAM) -> i32 {
    // SAFETY: `data` is the address of the live Vec passed by `gdi_monitors` for the duration of the call.
    let v = unsafe { &mut *(data as *mut Vec<HMONITOR>) };
    if v.len() >= MAX_HMONITORS {
        return 0; // bounded: stop the enumeration
    }
    v.push(h);
    1
}

/// The HMONITORs of the desktop with their GDI name, primary flag and DPI (no device context: `hdc` and the clip are null).
fn gdi_monitors() -> Vec<RawGdiMonitor> {
    let mut handles: Vec<HMONITOR> = Vec::new();
    // SAFETY: null device context and clip = every monitor (documented); the callback gets the address of the live Vec, used only during this call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            &mut handles as *mut Vec<HMONITOR> as LPARAM,
        )
    };
    let mut out = Vec::new();
    for h in handles {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: `cbSize` says the live struct is a MONITORINFOEXW, which starts with MONITORINFO (documented).
        let ok =
            unsafe { GetMonitorInfoW(h, (&mut info as *mut MONITORINFOEXW).cast::<MONITORINFO>()) }
                != 0;
        if !ok {
            continue; // the monitor went away between the two calls: the topology reading notices the change
        }
        let (mut dx, mut dy) = (0u32, 0u32);
        // SAFETY: valid handle from the enumeration; the outputs are live locals.
        let dpi = (unsafe { GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) } == 0)
            .then_some(dx);
        out.push(RawGdiMonitor {
            hmonitor: h as usize as u64,
            gdi_name: wide(&info.szDevice),
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            dpi,
        });
    }
    out
}
