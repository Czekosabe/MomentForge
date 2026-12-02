//! Own-process resource counters (handles, private bytes, working set, per-process GPU memory, COM reference counts) for the lifecycle tests.
//! EXPERIMENTAL.

#![allow(unsafe_code)] // Win32 queries on the current process and read-only DXGI/COM probes; SAFETY comments below (docs/UNSAFE_INVENTORY.md)

use windows::Win32::Graphics::Dxgi::{
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
    DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter1, IDXGIAdapter3,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

/// Open handles of this process.
#[must_use]
pub fn handles() -> u32 {
    let mut n = 0u32;
    // SAFETY: the pseudo handle of the current process is always valid; `n` is a live local.
    let _ = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n) };
    n
}

/// Private bytes (commit charge) of this process.
#[must_use]
pub fn private_bytes() -> u64 {
    let mut c = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: `c` is a live local with `cb` set; PROCESS_MEMORY_COUNTERS_EX starts with the layout of PROCESS_MEMORY_COUNTERS, as documented.
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut c).cast::<PROCESS_MEMORY_COUNTERS>(),
            c.cb,
        )
    };
    if ok.is_ok() { c.PrivateUsage as u64 } else { 0 }
}

/// Working set of this process (bytes).
#[must_use]
pub fn working_set() -> u64 {
    let mut c = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: as in `private_bytes` (live local with `cb` set, documented layout prefix).
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut c).cast::<PROCESS_MEMORY_COUNTERS>(),
            c.cb,
        )
    };
    if ok.is_ok() {
        c.WorkingSetSize as u64
    } else {
        0
    }
}

/// GPU memory currently used BY THIS PROCESS on `adapter`: `(dedicated/local, shared/non-local)` in bytes, from `IDXGIAdapter3::QueryVideoMemoryInfo`.
/// This is the operating-system view of the process's allocations; memory the driver keeps inside its own pools may be counted differently.
#[must_use]
pub fn gpu_memory(adapter: &IDXGIAdapter1) -> Option<(u64, u64)> {
    let a3: IDXGIAdapter3 = windows::core::Interface::cast(adapter).ok()?;
    let mut local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    let mut non_local = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    // SAFETY: valid adapter interface; node 0; the out structures are live locals.
    unsafe {
        a3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut local)
            .ok()?;
        a3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &mut non_local)
            .ok()?;
    }
    Some((local.CurrentUsage, non_local.CurrentUsage))
}

/// Current reference count of a COM object (an `AddRef`/`Release` pair; diagnostic only, the value is a snapshot).
#[must_use]
pub fn com_refcount<T: windows::core::Interface>(object: &T) -> u32 {
    let raw = object.as_raw();
    // SAFETY: `raw` is a live COM interface pointer owned by `object`; every COM interface starts with the IUnknown vtable and the AddRef/Release
    // pair is balanced within this block.
    unsafe {
        let vtbl = *raw.cast::<*const windows::core::IUnknown_Vtbl>();
        let after_add = ((*vtbl).AddRef)(raw);
        ((*vtbl).Release)(raw);
        after_add.saturating_sub(1)
    }
}

/// Releases one reference through a raw pointer and returns the remaining count (0 = the object was destroyed). Consumes the wrapper WITHOUT
/// the usual `Drop` release: used to prove that no other holder kept the device alive. The caller must not use the object afterwards.
#[must_use]
pub fn release_and_count<T: windows::core::Interface>(object: T) -> u32 {
    let raw = object.into_raw();
    // SAFETY: `into_raw` transferred our single reference; `Release` returns the remaining count and the pointer is not used again.
    unsafe {
        let vtbl = *raw.cast::<*const windows::core::IUnknown_Vtbl>();
        ((*vtbl).Release)(raw)
    }
}
