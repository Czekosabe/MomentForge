//! Opt-in per-picture trace of the live recording path (Task 028, diagnostics of L-205/L-206).
//!
//! OFF unless a process calls [`enable`]; then every stage of a picture's life appends one fixed-size event to a BOUNDED in-memory list that is written out
//! once, at the end ([`write_csv`]). Nothing is written while recording (no I/O on the hot path), the list never grows past its capacity (further events
//! are only counted), and a disabled trace costs one atomic load per call. Events carry the picture's frame number, read back from the picture itself
//! ([`picture_id`], the pattern of [`crate::synthetic`]) - the same identifier the independent file check reads from the decoded file - and a time taken from
//! the monotonic clock (`Instant`, which is the QPC clock on Windows) relative to a process epoch whose QPC value the caller supplies, so that the traces of
//! several processes (test window, worker) can be placed on ONE timeline. This is a measurement aid for test sources; the product does not enable it.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// The stages of a picture's life on the way to the file. The numbers are part of the CSV format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Stage {
    /// The capture mechanism delivered a picture (callback). a = delivery sequence number, b = the capture's own timestamp (ns, QPC base) or -1.
    Arrive = 1,
    /// The callback offered it to the hand-off channel. a = sequence number, b = 1 accepted / 0 dropped because the channel was full.
    Handoff = 2,
    /// The picture was copied GPU -> CPU. a = sequence number, b = frame number read from the picture (-1: unreadable), c = copy time (us).
    Copied = 3,
    /// The picture was offered to a time slot. a = frame number, b = slot index (0 = alignment), c = 0 (unused), d = its stamp (ns since epoch, -1 none).
    Offered = 4,
    /// A picture left the slot stage without being chosen. a = frame number, b = slot index, c = frame number of the identical copy that replaced it / repeated the last chosen picture (merged: not a loss), or -1/-2 when it was THINNED (counted as superseded).
    Superseded = 5,
    /// A slot was closed. a = frame number chosen (-1: nothing, the slot will be repeated), b = slot index.
    Chosen = 6,
    /// The chosen picture was pushed to the encoder queue. a = frame number, b = slot index, c = 0 accepted / 1 evicted an older one / 2 rejected / 3 closed, d = evicted frame number.
    Queued = 7,
    /// A picture was written to the encoder's input. a = frame number, b = output index, c = write time (us).
    Written = 8,
    /// Alignment finished. a = slot-boundary phase (ns), b = pictures looked at.
    Armed = 9,
    /// One sample of the encoder helper process (Task 028 round 2, L-215): a = CPU time (100 ns units, user + kernel), b = bytes it has READ (its input pipe), c = bytes it has WRITTEN (its output file), d = idle time of the whole system (100 ns units, all CPUs).
    HelperProbe = 10,
    /// The writer took a picture from the encoder queue. a = frame index (slot), b = microseconds the writer waited for it, c = pictures still waiting after it, d = queue capacity.
    Popped = 11,
    /// One sample of the worker process itself: a = CPU time (100 ns units), b = system idle time, c = system busy time (kernel + user - idle; 100 ns units, all CPUs), d = 0.
    SelfProbe = 12,
}

/// One event. 48 bytes.
#[derive(Debug, Clone, Copy)]
pub struct Ev {
    pub t_ns: u64,
    pub stage: Stage,
    pub a: i64,
    pub b: i64,
    pub c: i64,
    pub d: i64,
}

struct Trace {
    epoch: Instant,
    epoch_qpc_ns: u64,
    cap: usize,
    events: Mutex<Vec<Ev>>,
    overflow: AtomicU64,
}

static TRACE: OnceLock<Trace> = OnceLock::new();

/// Process id of the encoder helper, published for the measurement probe (0 = none). Written only while the trace is on.
static HELPER_PID: AtomicU32 = AtomicU32::new(0);

/// Publishes the id of the encoder helper process (only when the trace is enabled; otherwise a no-op).
pub fn set_helper_pid(pid: u32) {
    if enabled() {
        HELPER_PID.store(pid, Ordering::Relaxed);
    }
}

/// The id of the encoder helper process published by [`set_helper_pid`], or 0.
pub fn helper_pid() -> u32 {
    HELPER_PID.load(Ordering::Relaxed)
}

/// Turns the trace on for this process (once). `epoch_qpc_ns` is the QPC reading, in nanoseconds, taken at the moment of this call; `capacity` bounds the
/// number of events. Returns false when it was already enabled.
pub fn enable(epoch_qpc_ns: u64, capacity: usize) -> bool {
    TRACE
        .set(Trace {
            epoch: Instant::now(),
            epoch_qpc_ns,
            cap: capacity.clamp(1024, 4_000_000),
            events: Mutex::new(Vec::with_capacity(capacity.clamp(1024, 4_000_000))),
            overflow: AtomicU64::new(0),
        })
        .is_ok()
}

pub fn enabled() -> bool {
    TRACE.get().is_some()
}

/// Nanoseconds from the epoch of the trace to `at` (0 when `at` is before it; -1 when the trace is off).
pub fn since_epoch_ns(at: Instant) -> i64 {
    TRACE.get().map_or(-1, |t| {
        i64::try_from(at.saturating_duration_since(t.epoch).as_nanos()).unwrap_or(i64::MAX)
    })
}

pub fn emit(stage: Stage, a: i64, b: i64, c: i64, d: i64) {
    if TRACE.get().is_none() {
        return;
    }
    emit_at(Instant::now(), stage, a, b, c, d);
}

pub fn emit_at(at: Instant, stage: Stage, a: i64, b: i64, c: i64, d: i64) {
    let Some(t) = TRACE.get() else { return };
    let ev = Ev {
        t_ns: u64::try_from(at.saturating_duration_since(t.epoch).as_nanos()).unwrap_or(u64::MAX),
        stage,
        a,
        b,
        c,
        d,
    };
    match t.events.lock() {
        Ok(mut v) if v.len() < t.cap => v.push(ev),
        _ => {
            t.overflow.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The frame number carried by a BGRA picture of `width` pixels per row, or -1 when it is not (or no longer) a numbered picture.
pub fn picture_id(data: &[u8], width: usize) -> i64 {
    if width == 0 || data.len() < width * 4 * (crate::synthetic::BLOCK * 2) {
        return -1;
    }
    crate::synthetic::read_index(|x, y| data.get((y * width + x) * 4).copied().unwrap_or(0))
        .map_or(-1, i64::from)
}

/// Writes the trace as CSV: a header line with the epoch, then `t_ns,stage,a,b,c,d` per event (absolute QPC time = epoch_qpc_ns + t_ns).
pub fn write_csv(path: &Path) -> std::io::Result<()> {
    let Some(t) = TRACE.get() else {
        return Ok(());
    };
    let events = t.events.lock().map(|v| v.clone()).unwrap_or_default();
    let mut w = std::io::BufWriter::new(std::fs::File::create(path)?);
    writeln!(
        w,
        "#epoch_qpc_ns={},events={},overflow={}",
        t.epoch_qpc_ns,
        events.len(),
        t.overflow.load(Ordering::Relaxed)
    )?;
    for e in events {
        writeln!(
            w,
            "{},{},{},{},{},{}",
            e.t_ns, e.stage as u8, e.a, e.b, e.c, e.d
        )?;
    }
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_carries_its_number_and_a_foreign_one_does_not() {
        let (w, h) = (640usize, 64usize);
        let mut buf = vec![0u8; w * h * 4];
        crate::synthetic::fill_bgra(&mut buf, w, h, 123_456);
        assert_eq!(picture_id(&buf, w), 123_456);
        // a flat picture is not numbered
        assert_eq!(picture_id(&vec![77u8; w * h * 4], w), -1);
        // too small to hold the pattern
        assert_eq!(picture_id(&buf[..100], w), -1);
        assert_eq!(picture_id(&buf, 0), -1);
    }

    #[test]
    fn a_disabled_trace_records_nothing_and_costs_no_state() {
        // (the global is shared by the tests of this process: only the disabled-by-default contract is checked, `enable` is exercised by the integration tests)
        if !enabled() {
            emit(Stage::Arrive, 1, 2, 3, 4);
            assert_eq!(since_epoch_ns(Instant::now()), -1);
        }
    }
}
