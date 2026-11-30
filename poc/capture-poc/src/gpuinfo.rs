//! DXGI adapter / output inventory and D3D11 device creation on a chosen adapter (no guessing from enumeration order:
//! adapters are selected by LUID and every result records the LUID that was actually used).

#![allow(unsafe_code)] // thin FFI calls over the windows crate; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md)

use mf_harness::json::Json;
use windows::Win32::Foundation::{HMODULE, LUID};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_0,
    D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Multithread,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter, IDXGIAdapter1, IDXGIFactory1,
    IDXGIOutput,
};
use windows::core::{Error, Interface, Result};

/// `0xHHHHHHHH_0xLLLLLLLL`, the notation used by the Windows GPU performance counters (`luid_0x..._0x...`).
pub fn luid_text(l: LUID) -> String {
    format!("0x{:08X}_0x{:08X}", l.HighPart as u32, l.LowPart)
}

fn wide_to_string(w: &[u16]) -> String {
    let end = w.iter().position(|c| *c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}

/// One display output of an adapter.
#[derive(Debug, Clone)]
pub struct OutputInfo {
    /// `\\.\DISPLAYn`.
    pub device_name: String,
    /// Desktop coordinates `(left, top, right, bottom)`.
    pub rect: (i32, i32, i32, i32),
    /// Attached to the desktop.
    pub attached: bool,
}

/// One DXGI adapter.
#[derive(Debug, Clone)]
pub struct AdapterInfo {
    /// Enumeration index (NOT an identity).
    pub index: u32,
    /// Description.
    pub name: String,
    /// LUID text.
    pub luid: String,
    /// PCI vendor id.
    pub vendor_id: u32,
    /// PCI device id.
    pub device_id: u32,
    /// Dedicated video memory (bytes).
    pub dedicated_video: u64,
    /// Dedicated system memory (bytes).
    pub dedicated_system: u64,
    /// Shared system memory (bytes).
    pub shared_system: u64,
    /// `DXGI_ADAPTER_FLAG_SOFTWARE`.
    pub software: bool,
    /// Outputs attached to this adapter.
    pub outputs: Vec<OutputInfo>,
    /// Result of creating a D3D11 device on this adapter: feature level or the error.
    pub d3d11: std::result::Result<String, String>,
}

fn feature_level_name(l: D3D_FEATURE_LEVEL) -> &'static str {
    match l {
        D3D_FEATURE_LEVEL_11_1 => "11_1",
        D3D_FEATURE_LEVEL_11_0 => "11_0",
        D3D_FEATURE_LEVEL_10_1 => "10_1",
        D3D_FEATURE_LEVEL_10_0 => "10_0",
        _ => "other",
    }
}

/// Creates a D3D11 device (BGRA support, multithread-protected) on `adapter` (or the default hardware adapter).
pub fn create_device(
    adapter: Option<&IDXGIAdapter1>,
) -> Result<(ID3D11Device, ID3D11DeviceContext, String)> {
    let levels = [
        D3D_FEATURE_LEVEL_11_1,
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
    ];
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;
    let mut level = D3D_FEATURE_LEVEL_10_0;
    let base: Option<IDXGIAdapter> = adapter.map(|a| a.cast()).transpose()?;
    let driver = if base.is_some() {
        D3D_DRIVER_TYPE_UNKNOWN
    } else {
        D3D_DRIVER_TYPE_HARDWARE
    };
    // SAFETY: all pointers refer to live locals; with a non-null adapter the driver type must be UNKNOWN (documented).
    unsafe {
        D3D11CreateDevice(
            base.as_ref(),
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            Some(&mut level),
            Some(&mut context),
        )?;
    }
    let device =
        device.ok_or_else(|| Error::from_hresult(windows::Win32::Foundation::E_POINTER))?;
    let context =
        context.ok_or_else(|| Error::from_hresult(windows::Win32::Foundation::E_POINTER))?;
    // The WinRT capture runtime may touch the device from its own threads: enable the documented protection.
    if let Ok(mt) = context.cast::<ID3D11Multithread>() {
        // SAFETY: valid COM interface; the call only toggles an internal lock.
        let _ = unsafe { mt.SetMultithreadProtected(true) };
    }
    Ok((device, context, feature_level_name(level).to_string()))
}

/// Finds an adapter by LUID text (case-insensitive); `None` selects adapter index 0 (the one driving the primary output).
pub fn find_adapter(luid: Option<&str>) -> Result<IDXGIAdapter1> {
    // SAFETY: plain factory creation.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
    let mut i = 0;
    loop {
        // SAFETY: valid factory; DXGI_ERROR_NOT_FOUND ends the loop through the error path.
        let a = unsafe { factory.EnumAdapters1(i) }?;
        match luid {
            None => return Ok(a),
            Some(want) => {
                // SAFETY: valid adapter.
                let d = unsafe { a.GetDesc1() }?;
                if luid_text(d.AdapterLuid).eq_ignore_ascii_case(want) {
                    return Ok(a);
                }
            }
        }
        i += 1;
    }
}

/// Enumerates adapters and their outputs and tries to create a D3D11 device on each.
pub fn enumerate() -> Result<Vec<AdapterInfo>> {
    // SAFETY: plain factory creation.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
    let mut out = Vec::new();
    let mut i = 0;
    // SAFETY: valid factory; the loop ends when EnumAdapters1 fails with DXGI_ERROR_NOT_FOUND.
    while let Ok(a) = unsafe { factory.EnumAdapters1(i) } {
        // SAFETY: valid adapter.
        let d = unsafe { a.GetDesc1() }?;
        let mut outputs = Vec::new();
        let mut o = 0;
        // SAFETY: valid adapter; the loop ends at DXGI_ERROR_NOT_FOUND.
        while let Ok(op) = unsafe { a.EnumOutputs(o) } {
            let op: IDXGIOutput = op;
            // SAFETY: valid output.
            if let Ok(od) = unsafe { op.GetDesc() } {
                let r = od.DesktopCoordinates;
                outputs.push(OutputInfo {
                    device_name: wide_to_string(&od.DeviceName),
                    rect: (r.left, r.top, r.right, r.bottom),
                    attached: od.AttachedToDesktop.as_bool(),
                });
            }
            o += 1;
        }
        let d3d11 = create_device(Some(&a))
            .map(|(_, _, l)| l)
            .map_err(|e| format!("{e}"));
        out.push(AdapterInfo {
            index: i,
            name: wide_to_string(&d.Description),
            luid: luid_text(d.AdapterLuid),
            vendor_id: d.VendorId,
            device_id: d.DeviceId,
            dedicated_video: d.DedicatedVideoMemory as u64,
            dedicated_system: d.DedicatedSystemMemory as u64,
            shared_system: d.SharedSystemMemory as u64,
            software: (d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0,
            outputs,
            d3d11,
        });
        i += 1;
    }
    Ok(out)
}

/// JSON of the inventory.
pub fn inventory_json(list: &[AdapterInfo]) -> Json {
    Json::Arr(
        list.iter()
            .map(|a| {
                Json::obj([
                    (
                        "enumeration_index_not_identity",
                        Json::UInt(u64::from(a.index)),
                    ),
                    ("name", Json::str(a.name.clone())),
                    ("luid", Json::str(a.luid.clone())),
                    ("vendor_id", Json::str(format!("0x{:04X}", a.vendor_id))),
                    ("device_id", Json::str(format!("0x{:04X}", a.device_id))),
                    (
                        "dedicated_video_memory_bytes",
                        Json::UInt(a.dedicated_video),
                    ),
                    (
                        "dedicated_system_memory_bytes",
                        Json::UInt(a.dedicated_system),
                    ),
                    ("shared_system_memory_bytes", Json::UInt(a.shared_system)),
                    ("software_adapter", Json::Bool(a.software)),
                    (
                        "outputs",
                        Json::Arr(
                            a.outputs
                                .iter()
                                .map(|o| {
                                    Json::obj([
                                        ("device_name", Json::str(o.device_name.clone())),
                                        (
                                            "desktop_rect",
                                            Json::str(format!(
                                                "{},{},{},{}",
                                                o.rect.0, o.rect.1, o.rect.2, o.rect.3
                                            )),
                                        ),
                                        ("attached_to_desktop", Json::Bool(o.attached)),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                    (
                        "d3d11_device",
                        match &a.d3d11 {
                            Ok(l) => Json::obj([
                                ("created", Json::Bool(true)),
                                ("feature_level", Json::str(l.clone())),
                            ]),
                            Err(e) => Json::obj([
                                ("created", Json::Bool(false)),
                                ("error", Json::str(e.clone())),
                            ]),
                        },
                    ),
                ])
            })
            .collect(),
    )
}
