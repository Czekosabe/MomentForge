//! A measurement probe for the encoder helper and the worker itself (Task 028 round 2, L-215 / L-214; test sources only).
//!
//! While the per-picture trace is on, one thread samples every 10 ms (a) the encoder helper process (CPU time, bytes it has read from its input pipe,
//! bytes it has written to its output file) and (b) the worker process (CPU time), both together with the idle and busy time of the whole system, and
//! appends the samples to the trace (`Stage::HelperProbe`, `Stage::SelfProbe`). From these a stall of the helper can be told from a stall of the system:
//! a helper that does not read for 1.9 s while its CPU time stands still and the system is idle is blocked on something it waits for (a device, a lock);
//! a helper that burns CPU is working; a system whose idle time stands still is saturated. The probe only reads counters (no handle to anything but the two
//! processes, `PROCESS_QUERY_INFORMATION` only), writes nothing outside the bounded trace and ends when the stop flag is set. The product does not start it.
#![allow(unsafe_code)]

use recording_core::trace::{self, Stage};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessIoCounters, GetProcessTimes, GetSystemTimes, IO_COUNTERS,
    OpenProcess, PROCESS_QUERY_INFORMATION,
};

/// Sampling period of the probe.
const PERIOD: Duration = Duration::from_millis(10);

fn ft(f: FILETIME) -> i64 {
    i64::try_from((u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime))
        .unwrap_or(i64::MAX)
}

/// A process handle opened by the probe (closed on drop). The pseudo handle of the current process is never closed.
struct Proc {
    h: HANDLE,
    owned: bool,
}

impl Drop for Proc {
    fn drop(&mut self) {
        if self.owned && !self.h.is_null() {
            // SAFETY: a handle this struct opened with `OpenProcess` and closes exactly once.
            unsafe { CloseHandle(self.h) };
        }
    }
}

impl Proc {
    fn this() -> Proc {
        Proc {
            // SAFETY: returns a pseudo handle that needs no closing.
            h: unsafe { GetCurrentProcess() },
            owned: false,
        }
    }

    fn open(pid: u32) -> Option<Proc> {
        // SAFETY: plain call; a null result means the process cannot be opened.
        let h = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, 0, pid) };
        (!h.is_null()).then_some(Proc { h, owned: true })
    }

    /// Kernel + user CPU time in 100 ns units.
    fn cpu(&self) -> Option<i64> {
        let z = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut c, mut e, mut k, mut u) = (z, z, z, z);
        // SAFETY: valid process handle and four live FILETIME locals the call writes.
        let ok = unsafe { GetProcessTimes(self.h, &mut c, &mut e, &mut k, &mut u) };
        (ok != 0).then(|| ft(k).saturating_add(ft(u)))
    }

    /// Bytes read and written through the process's I/O (pipes and files).
    fn io_bytes(&self) -> Option<(i64, i64)> {
        // SAFETY: an all-zero IO_COUNTERS is a valid value; the call writes into this live local.
        let mut io: IO_COUNTERS = unsafe { std::mem::zeroed() };
        // SAFETY: valid process handle and a live out parameter.
        let ok = unsafe { GetProcessIoCounters(self.h, &mut io) };
        (ok != 0).then(|| {
            (
                i64::try_from(io.ReadTransferCount).unwrap_or(i64::MAX),
                i64::try_from(io.WriteTransferCount).unwrap_or(i64::MAX),
            )
        })
    }
}

/// Idle time and busy time (kernel + user - idle) of the whole system, summed over all CPUs, in 100 ns units.
fn system_times() -> Option<(i64, i64)> {
    let z = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut i, mut k, mut u) = (z, z, z);
    // SAFETY: three live FILETIME locals the call writes.
    let ok = unsafe { GetSystemTimes(&mut i, &mut k, &mut u) };
    (ok != 0).then(|| (ft(i), ft(k).saturating_add(ft(u)).saturating_sub(ft(i))))
}

/// Starts the probe thread. Nothing happens (and `None` is returned) when the trace is off.
pub fn spawn(stop: Arc<AtomicBool>) -> Option<JoinHandle<()>> {
    if !trace::enabled() {
        return None;
    }
    std::thread::Builder::new()
        .name("mf-probe".into())
        .spawn(move || {
            let me = Proc::this();
            let mut helper: Option<(u32, Proc)> = None;
            while !stop.load(Ordering::Relaxed) {
                let pid = trace::helper_pid();
                if pid != 0 && helper.as_ref().is_none_or(|(p, _)| *p != pid) {
                    helper = Proc::open(pid).map(|h| (pid, h));
                }
                let sys = system_times();
                if let (Some((idle, busy)), Some(cpu)) = (sys, me.cpu()) {
                    trace::emit(Stage::SelfProbe, cpu, idle, busy, 0);
                }
                if let Some((_, h)) = &helper
                    && let (Some(cpu), Some((r, w))) = (h.cpu(), h.io_bytes())
                {
                    trace::emit(Stage::HelperProbe, cpu, r, w, sys.map_or(-1, |s| s.0));
                }
                std::thread::sleep(PERIOD);
            }
        })
        .ok()
}
