//! The QPC clock in nanoseconds and the switch of the per-picture trace (Task 028, measurement aid for test sources).
//!
//! `std::time::Instant` is the QPC clock on Windows, but its absolute value is not readable; the trace of `recording_core::trace` therefore stores times
//! relative to an epoch and the QPC reading taken at that epoch, so that the traces of several processes (test window, worker) share one timeline.
#![allow(unsafe_code)]

use std::sync::OnceLock;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

fn freq() -> u128 {
    static FREQ: OnceLock<u128> = OnceLock::new();
    *FREQ.get_or_init(|| {
        let mut f = 0i64;
        // SAFETY: `f` is a live local; the call only writes the frequency (it cannot fail on Windows XP and later).
        unsafe { QueryPerformanceFrequency(&mut f) };
        u128::try_from(f).unwrap_or(1).max(1)
    })
}

/// A QPC reading in ticks converted to nanoseconds.
pub fn ticks_to_ns(ticks: i64) -> u64 {
    u64::try_from(u128::try_from(ticks).unwrap_or(0) * 1_000_000_000 / freq()).unwrap_or(u64::MAX)
}

/// The QPC reading now, in nanoseconds since the counter's origin (system boot).
pub fn qpc_ns() -> u64 {
    let mut c = 0i64;
    // SAFETY: `c` is a live local; the call only writes the counter.
    unsafe { QueryPerformanceCounter(&mut c) };
    ticks_to_ns(c)
}

/// Turns the per-picture trace of this process on (bounded: 900 000 events, about 43 MiB at most).
pub fn enable_trace() -> bool {
    recording_core::trace::enable(qpc_ns(), 900_000)
}
